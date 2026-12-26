//! Thread-safe broadcast runtime.
//!
//! Owns the admin service/config, timestamped feed cache, rotation schedule,
//! assembled page library and CPU renderer. All public operations take
//! explicit Unix timestamps so scheduling, cache pacing and tests stay
//! deterministic; the worker thread samples the wall clock only at its edge.

use crate::feed::{retain_configured_feeds, FeedFetcher, RefreshCoordinator, RefreshOutcome};
use crate::pages::{build_page_library, PageLibrary};
use crate::schedule::RotationSchedule;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use telefact_core::admin::{AdminError, AdminService, NewSection, SectionUpdate};
use telefact_core::cache::CacheError;
use telefact_core::config::ConfigError;
use telefact_core::timing::{format_timestamp_utc, frame_index_at, frames_to_nanos, unix_secs_now};
use telefact_core::{
    ConfigSettings, FeedCache, RotationSettings, RssFeed, SectionConfig, TeletextPage,
};
use telefact_render::{Frame, RenderConfig, RenderError, Renderer};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error(transparent)]
    Admin(#[from] AdminError),
    #[error(transparent)]
    Cache(#[from] CacheError),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Render(#[from] RenderError),
    #[error("runtime state lock poisoned")]
    LockPoisoned,
}

struct RuntimeState {
    admin: AdminService,
    cache: FeedCache,
    schedule: RotationSchedule,
    coordinator: RefreshCoordinator,
    pages: PageLibrary,
    last_outcomes: Vec<RefreshOutcome>,
}

/// Point-in-time view of the feed cache and most recent refresh outcomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheSnapshot {
    pub cache: FeedCache,
    pub last_outcomes: Vec<RefreshOutcome>,
}

/// Page/timestamp selected for one broadcast frame instant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameSnapshot {
    pub frame_index: u64,
    pub timestamp: String,
    pub page: TeletextPage,
    pub page_number: u16,
    pub slot_index: Option<usize>,
}

/// Cloneable handle shared by the control room, worker thread and output loop.
#[derive(Clone)]
pub struct BroadcastRuntime {
    state: Arc<Mutex<RuntimeState>>,
    fetcher: Arc<dyn FeedFetcher>,
    cache_path: Option<PathBuf>,
    renderer: Arc<Renderer>,
    start_unix_nanos: u64,
    fps: u32,
}

impl BroadcastRuntime {
    /// Create a runtime from config, optional config/cache paths and a feed
    /// source. The stream clock starts at `start_unix_nanos`.
    pub fn new(
        config: ConfigSettings,
        config_path: Option<PathBuf>,
        cache_path: Option<PathBuf>,
        fetcher: Arc<dyn FeedFetcher>,
        start_unix_nanos: u64,
    ) -> Result<Self, RuntimeError> {
        let render_config = RenderConfig::from_broadcast_settings(&config.broadcast)?;
        let fps = render_config.fps;
        let renderer = Renderer::new(render_config)?;
        let admin = AdminService::new(config, config_path);

        let mut cache = match &cache_path {
            Some(path) if path.exists() => FeedCache::load_from(path)?,
            _ => FeedCache::new(),
        };
        let before = cache.clone();
        retain_configured_feeds(admin.config(), &mut cache);
        if cache != before {
            if let Some(path) = &cache_path {
                cache.save_to(path)?;
            }
        }

        let schedule = RotationSchedule::new(admin.config(), fps, start_unix_nanos);
        let pages = build_page_library(admin.config(), &cache);
        Ok(Self {
            state: Arc::new(Mutex::new(RuntimeState {
                admin,
                cache,
                schedule,
                coordinator: RefreshCoordinator::new(),
                pages,
                last_outcomes: Vec::new(),
            })),
            fetcher,
            cache_path,
            renderer: Arc::new(renderer),
            start_unix_nanos,
            fps,
        })
    }

    pub fn fps(&self) -> u32 {
        self.fps
    }

    pub fn start_unix_nanos(&self) -> u64 {
        self.start_unix_nanos
    }

    pub fn frame_index_at(&self, now_unix_nanos: u64) -> u64 {
        frame_index_at(now_unix_nanos, self.start_unix_nanos, self.fps)
    }

    /// Absolute wall-clock start of `frame_index` on the exact rational clock.
    pub fn frame_start_nanos(&self, frame_index: u64) -> u64 {
        self.start_unix_nanos
            .saturating_add(frames_to_nanos(frame_index, self.fps))
    }

    /// Current configuration snapshot.
    pub fn config(&self) -> Result<ConfigSettings, RuntimeError> {
        Ok(self.lock_state()?.admin.config().clone())
    }

    /// Current cache and last batch of refresh outcomes.
    pub fn cache_snapshot(&self) -> Result<CacheSnapshot, RuntimeError> {
        let state = self.lock_state()?;
        Ok(CacheSnapshot {
            cache: state.cache.clone(),
            last_outcomes: state.last_outcomes.clone(),
        })
    }

    /// Admin section operations apply live: validate, persist atomic config,
    /// prune stale cache entries, rebuild the rotation and page library.
    pub fn add_section(
        &self,
        new: NewSection,
        now_unix_nanos: u64,
    ) -> Result<SectionConfig, RuntimeError> {
        self.apply_config_change(now_unix_nanos, |admin| admin.add_section(new))
    }

    pub fn update_section(
        &self,
        id: &str,
        update: SectionUpdate,
        now_unix_nanos: u64,
    ) -> Result<SectionConfig, RuntimeError> {
        self.apply_config_change(now_unix_nanos, |admin| admin.update_section(id, update))
    }

    pub fn remove_section(
        &self,
        id: &str,
        now_unix_nanos: u64,
    ) -> Result<SectionConfig, RuntimeError> {
        self.apply_config_change(now_unix_nanos, |admin| admin.remove_section(id))
    }

    pub fn set_section_enabled(
        &self,
        id: &str,
        enabled: bool,
        now_unix_nanos: u64,
    ) -> Result<SectionConfig, RuntimeError> {
        self.apply_config_change(now_unix_nanos, |admin| {
            admin.set_section_enabled(id, enabled)
        })
    }

    pub fn move_section(
        &self,
        id: &str,
        delta: isize,
        now_unix_nanos: u64,
    ) -> Result<(), RuntimeError> {
        self.apply_config_change(now_unix_nanos, |admin| admin.move_section(id, delta))
    }

    pub fn reorder_sections(
        &self,
        ids: &[String],
        now_unix_nanos: u64,
    ) -> Result<(), RuntimeError> {
        self.apply_config_change(now_unix_nanos, |admin| admin.reorder_sections(ids))
    }

    pub fn set_rotation(
        &self,
        rotation: RotationSettings,
        now_unix_nanos: u64,
    ) -> Result<(), RuntimeError> {
        self.apply_config_change(now_unix_nanos, |admin| admin.set_rotation(rotation))
    }

    pub fn set_page_dwell_seconds(
        &self,
        seconds: u32,
        now_unix_nanos: u64,
    ) -> Result<(), RuntimeError> {
        self.apply_config_change(now_unix_nanos, |admin| {
            admin.set_page_dwell_seconds(seconds)
        })
    }

    pub fn set_include_index(
        &self,
        include: bool,
        now_unix_nanos: u64,
    ) -> Result<(), RuntimeError> {
        self.apply_config_change(now_unix_nanos, |admin| admin.set_include_index(include))
    }

    /// Enabled, due feed sections at `now_secs` (kept as owned snapshots so
    /// network fetches happen outside the runtime lock).
    pub fn due_sections(&self, now_secs: u64) -> Result<Vec<SectionConfig>, RuntimeError> {
        let mut guard = self.lock_state()?;
        let state = &mut *guard;
        Ok(state
            .coordinator
            .due_sections(state.admin.config(), &state.cache, now_secs))
    }

    /// Apply one fetch result with its completion timestamp, persist the cache
    /// if it changed, and rebuild pages from the new cache snapshot.
    pub fn apply_refresh_result(
        &self,
        section: &SectionConfig,
        result: Result<RssFeed, String>,
        attempt_now: u64,
    ) -> Result<Option<RefreshOutcome>, RuntimeError> {
        let mut guard = self.lock_state()?;
        let state = &mut *guard;
        let configured_urls: Vec<String> = state
            .admin
            .config()
            .sections
            .iter()
            .filter(|item| item.enabled && !item.feed_url.trim().is_empty())
            .map(|item| item.feed_url.clone())
            .collect();
        if !configured_urls.iter().any(|url| url == &section.feed_url) {
            state.coordinator.retain_urls(
                state
                    .admin
                    .config()
                    .sections
                    .iter()
                    .map(|item| item.feed_url.as_str()),
            );
            return Ok(None);
        }

        let before = state.cache.clone();
        let outcome =
            state
                .coordinator
                .apply_result(section, result, &mut state.cache, attempt_now);
        retain_configured_feeds(state.admin.config(), &mut state.cache);
        state.coordinator.retain_urls(
            state
                .admin
                .config()
                .sections
                .iter()
                .map(|item| item.feed_url.as_str()),
        );
        if state.cache != before {
            if let Some(path) = &self.cache_path {
                state.cache.save_to(path)?;
            }
            state.pages = build_page_library(state.admin.config(), &state.cache);
        }
        Ok(Some(outcome))
    }

    /// Deterministic single-timestamp refresh for tests/tools: due selection
    /// and attempt timestamps both use `now_secs`.
    pub fn refresh_once_at(&self, now_secs: u64) -> Result<Vec<RefreshOutcome>, RuntimeError> {
        let due = self.due_sections(now_secs)?;
        let mut outcomes = Vec::new();
        for section in due {
            let result = self.fetcher.fetch(&section.feed_url);
            if let Some(outcome) = self.apply_refresh_result(&section, result, now_secs)? {
                outcomes.push(outcome);
            }
        }
        let mut guard = self.lock_state()?;
        guard.last_outcomes = outcomes.clone();
        Ok(outcomes)
    }

    /// Production refresh batch: due time is sampled before fetching and each
    /// attempt is timestamped at the moment its fetch completes.
    pub fn refresh_cycle(&self) -> Result<Vec<RefreshOutcome>, RuntimeError> {
        let due = self.due_sections(unix_secs_now())?;
        let mut outcomes = Vec::new();
        for section in due {
            let result = self.fetcher.fetch(&section.feed_url);
            let attempt_now = unix_secs_now();
            if let Some(outcome) = self.apply_refresh_result(&section, result, attempt_now)? {
                outcomes.push(outcome);
            }
        }
        if !outcomes.is_empty() {
            let mut guard = self.lock_state()?;
            guard.last_outcomes = outcomes.clone();
        }
        Ok(outcomes)
    }

    /// Spawn a background feed worker. It refreshes immediately and then every
    /// `poll_interval` until the handle is shut down.
    pub fn spawn_worker(&self, poll_interval: Duration) -> WorkerHandle {
        let runtime = self.clone();
        let signal = Arc::new(WorkerSignal::default());
        let thread_signal = signal.clone();
        let join = thread::spawn(move || {
            while !thread_signal.is_stopped() {
                if let Err(err) = runtime.refresh_cycle() {
                    eprintln!("[feed] refresh failed: {err}");
                }
                if thread_signal.is_stopped() {
                    break;
                }
                thread_signal.wait_timeout(poll_interval);
            }
        });
        WorkerHandle {
            signal,
            join: Some(join),
        }
    }

    /// Select the page, timestamp and slot for `now_unix_nanos`.
    pub fn snapshot_at(&self, now_unix_nanos: u64) -> Result<FrameSnapshot, RuntimeError> {
        let state = self.lock_state()?;
        let frame_index = frame_index_at(now_unix_nanos, self.start_unix_nanos, self.fps);
        let frame_start = self
            .start_unix_nanos
            .saturating_add(frames_to_nanos(frame_index, self.fps));
        let timestamp = format_timestamp_utc(frame_start / 1_000_000_000);

        let (slot_index, page) = match state.schedule.position_at(now_unix_nanos) {
            Some(position) => match state.schedule.slots().get(position.slot_index) {
                Some(slot) => (
                    Some(position.slot_index),
                    state.pages.page_for_slot(slot).clone(),
                ),
                None => (None, state.pages.standby().clone()),
            },
            None => (None, state.pages.standby().clone()),
        };

        Ok(FrameSnapshot {
            frame_index,
            timestamp,
            page_number: page.page_number,
            page,
            slot_index,
        })
    }

    /// Render a previously captured snapshot with the shared CPU renderer.
    pub fn render_snapshot(&self, snapshot: &FrameSnapshot) -> Frame {
        self.renderer
            .render_page(&snapshot.page, &snapshot.timestamp, snapshot.frame_index)
    }

    /// Snapshot and render the frame for `now_unix_nanos`.
    pub fn render_at(&self, now_unix_nanos: u64) -> Result<Frame, RuntimeError> {
        let snapshot = self.snapshot_at(now_unix_nanos)?;
        Ok(self.render_snapshot(&snapshot))
    }

    fn lock_state(&self) -> Result<MutexGuard<'_, RuntimeState>, RuntimeError> {
        self.state.lock().map_err(|_| RuntimeError::LockPoisoned)
    }

    fn apply_config_change<T>(
        &self,
        now_unix_nanos: u64,
        change: impl FnOnce(&mut AdminService) -> Result<T, AdminError>,
    ) -> Result<T, RuntimeError> {
        let mut guard = self.lock_state()?;
        let state = &mut *guard;
        let previous_admin = state.admin.clone();
        let result = change(&mut state.admin)?;
        if state.admin.path().is_some() {
            if let Err(err) = state.admin.save() {
                state.admin = previous_admin;
                return Err(err.into());
            }
        }

        let before_cache = state.cache.clone();
        retain_configured_feeds(state.admin.config(), &mut state.cache);
        state.coordinator.retain_urls(
            state
                .admin
                .config()
                .sections
                .iter()
                .map(|section| section.feed_url.as_str()),
        );
        state.schedule.reload(state.admin.config(), now_unix_nanos);
        state.pages = build_page_library(state.admin.config(), &state.cache);
        if state.cache != before_cache {
            if let Some(path) = &self.cache_path {
                state.cache.save_to(path)?;
            }
        }
        Ok(result)
    }
}

impl std::fmt::Debug for BroadcastRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BroadcastRuntime")
            .field("fps", &self.fps)
            .field("start_unix_nanos", &self.start_unix_nanos)
            .field("cache_path", &self.cache_path)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct WorkerSignal {
    stop: Mutex<bool>,
    condvar: Condvar,
}

impl WorkerSignal {
    fn is_stopped(&self) -> bool {
        *self
            .stop
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn wait_timeout(&self, timeout: Duration) {
        let guard = self
            .stop
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !*guard {
            let _ = self.condvar.wait_timeout(guard, timeout);
        }
    }

    fn stop(&self) {
        let mut guard = self
            .stop
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = true;
        self.condvar.notify_all();
    }
}

/// Handle for the background feed worker thread.
pub struct WorkerHandle {
    signal: Arc<WorkerSignal>,
    join: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    /// Request shutdown and wait for the worker to finish.
    pub fn shutdown(mut self) {
        self.signal.stop();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.signal.stop();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    use telefact_core::RssItem;

    const START: u64 = 1_797_940_800_000_000_000; // 22 Dec 2026 12:00:00 UTC
    const FRAME: u64 = 40_000_000; // 25 fps

    fn temp_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "telefact-runtime-{name}-{}-{nanos}.json",
            std::process::id()
        ))
    }

    fn feed(title: &str, items: &[&str]) -> RssFeed {
        RssFeed {
            title: title.to_owned(),
            items: items
                .iter()
                .map(|item| RssItem {
                    title: (*item).to_owned(),
                    description: "Body text".to_owned(),
                    link: String::new(),
                })
                .collect(),
        }
    }

    struct MapFetcher {
        results: Mutex<BTreeMap<String, Result<RssFeed, String>>>,
        calls: AtomicUsize,
    }

    impl MapFetcher {
        fn new(entries: Vec<(&str, Result<RssFeed, String>)>) -> Self {
            Self {
                results: Mutex::new(
                    entries
                        .into_iter()
                        .map(|(url, result)| (url.to_owned(), result))
                        .collect(),
                ),
                calls: AtomicUsize::new(0),
            }
        }
    }

    impl FeedFetcher for MapFetcher {
        fn fetch(&self, url: &str) -> Result<RssFeed, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.results
                .lock()
                .unwrap()
                .get(url)
                .cloned()
                .unwrap_or_else(|| Err("missing fixture".to_owned()))
        }
    }

    fn new_section(label: &str, page: u16, url: &str) -> NewSection {
        NewSection::new(label, page, url)
    }

    #[test]
    fn refresh_updates_cache_persists_and_renders_cached_stories() {
        let config_path = temp_path("refresh-config");
        let cache_path = temp_path("refresh-cache");
        let fetcher = Arc::new(MapFetcher::new(vec![(
            "https://example.com/news.xml",
            Ok(feed("News Feed", &["First Story", "Second Story"])),
        )]));
        let runtime = BroadcastRuntime::new(
            ConfigSettings::default(),
            Some(config_path.clone()),
            Some(cache_path.clone()),
            fetcher.clone(),
            START,
        )
        .unwrap();
        runtime
            .add_section(
                new_section("News", 200, "https://example.com/news.xml"),
                START,
            )
            .unwrap();
        runtime.set_page_dwell_seconds(2, START).unwrap();

        let outcomes = runtime.refresh_once_at(1_000).unwrap();
        assert_eq!(
            outcomes,
            vec![RefreshOutcome::Updated {
                url: "https://example.com/news.xml".to_owned()
            }]
        );
        assert_eq!(fetcher.calls.load(Ordering::SeqCst), 1);
        let snapshot = runtime.cache_snapshot().unwrap();
        let entry = snapshot.cache.get("https://example.com/news.xml").unwrap();
        assert_eq!(entry.fetched_at, 1_000);
        assert_eq!(entry.attempted_at, 1_000);
        assert_eq!(entry.feed.items.len(), 2);
        assert_eq!(snapshot.last_outcomes, outcomes);

        let persisted = FeedCache::load_from(&cache_path).unwrap();
        assert_eq!(persisted, snapshot.cache);
        let _ = fs::remove_file(&cache_path);
        let _ = fs::remove_file(&config_path);

        // Slot 0 index (50 frames) then story pages 200, 201.
        let at_start = runtime.snapshot_at(START).unwrap();
        assert_eq!(at_start.page_number, 100);
        assert_eq!(at_start.timestamp, "22 Dec 12:00");
        assert_eq!(at_start.frame_index, 0);

        let page200 = runtime.snapshot_at(START + 50 * FRAME).unwrap();
        assert_eq!(page200.page_number, 200);
        assert_eq!(page200.slot_index, Some(1));
        let title_row: String = page200.page.body_rows()[0]
            .iter()
            .map(|cell| cell.glyph as char)
            .collect();
        assert!(title_row.starts_with("First Story"));

        let page201 = runtime.snapshot_at(START + 100 * FRAME).unwrap();
        assert_eq!(page201.page_number, 201);

        let frame = runtime.render_at(START + 50 * FRAME).unwrap();
        assert_eq!(frame.width(), 1260);
        assert_eq!(frame.height(), 972);
        // One-cell black border at the frame edge.
        assert_eq!(frame.pixel(0, 0), Some([0, 0, 0, 255]));
        assert_eq!(frame.pixel(1259, 971), Some([0, 0, 0, 255]));

        // One minute after start the header timestamp advances with frame math.
        let later = runtime.snapshot_at(START + 60 * 1_000_000_000).unwrap();
        assert_eq!(later.timestamp, "22 Dec 12:01");
    }

    #[test]
    fn failed_refresh_keeps_last_good_and_paces_never_cached_feeds() {
        let config_path = temp_path("failure-config");
        let cache_path = temp_path("failure-cache");
        let news_url = "https://example.com/news.xml";
        let broken_url = "https://example.com/broken.xml";
        let fetcher = Arc::new(MapFetcher::new(vec![
            (news_url, Ok(feed("News", &["Good Story"]))),
            (broken_url, Err("HTTP 503".to_owned())),
        ]));
        let runtime = BroadcastRuntime::new(
            ConfigSettings::default(),
            Some(config_path.clone()),
            Some(cache_path.clone()),
            fetcher.clone(),
            START,
        )
        .unwrap();
        runtime
            .add_section(new_section("News", 200, news_url), START)
            .unwrap();
        runtime
            .add_section(new_section("Broken", 300, broken_url), START)
            .unwrap();

        let outcomes = runtime.refresh_once_at(1_000).unwrap();
        assert_eq!(outcomes.len(), 2);
        assert!(outcomes.contains(&RefreshOutcome::Updated {
            url: news_url.to_owned()
        }));
        assert!(outcomes.contains(&RefreshOutcome::FailedNoCache {
            url: broken_url.to_owned(),
            error: "HTTP 503".to_owned(),
            retry_at: 1_000 + 15 * 60,
        }));
        let snapshot = runtime.cache_snapshot().unwrap();
        assert!(snapshot.cache.get(news_url).is_some());
        assert!(snapshot.cache.get(broken_url).is_none());

        // 5 minutes later nothing is due: News refreshed at 1000, Broken paced
        // in-memory until 1900.
        assert!(runtime.refresh_once_at(1_300).unwrap().is_empty());
        assert_eq!(fetcher.calls.load(Ordering::SeqCst), 2);

        // Switch News fixture to failure and wait for its refresh interval.
        fetcher
            .results
            .lock()
            .unwrap()
            .insert(news_url.to_owned(), Err("timeout".to_owned()));
        runtime.set_page_dwell_seconds(2, START).unwrap(); // exercise config change too
        let outcomes = runtime.refresh_once_at(1_900).unwrap();
        assert!(outcomes.contains(&RefreshOutcome::FailedKeptLastGood {
            url: news_url.to_owned(),
            error: "timeout".to_owned(),
        }));
        assert!(outcomes.contains(&RefreshOutcome::FailedNoCache {
            url: broken_url.to_owned(),
            error: "HTTP 503".to_owned(),
            retry_at: 1_900 + 15 * 60,
        }));
        assert_eq!(fetcher.calls.load(Ordering::SeqCst), 4);
        let snapshot = runtime.cache_snapshot().unwrap();
        let entry = snapshot.cache.get(news_url).unwrap();
        assert_eq!(entry.fetched_at, 1_000);
        assert_eq!(entry.attempted_at, 1_900);
        assert_eq!(entry.last_error.as_deref(), Some("timeout"));
        assert_eq!(entry.feed.items[0].title, "Good Story");
        let persisted = FeedCache::load_from(&cache_path).unwrap();
        assert_eq!(persisted, snapshot.cache);

        let _ = fs::remove_file(&cache_path);
        let _ = fs::remove_file(&config_path);
    }

    #[test]
    fn admin_changes_persist_apply_live_and_prune_cache() {
        let config_path = temp_path("admin-config");
        let cache_path = temp_path("admin-cache");
        let news_url = "https://example.com/news.xml";
        let sport_url = "https://example.com/sport.xml";
        let fetcher = Arc::new(MapFetcher::new(vec![
            (news_url, Ok(feed("News", &["News One"]))),
            (sport_url, Ok(feed("Sport", &["Sport One"]))),
        ]));
        let runtime = BroadcastRuntime::new(
            ConfigSettings::default(),
            Some(config_path.clone()),
            Some(cache_path.clone()),
            fetcher,
            START,
        )
        .unwrap();

        let mut news_new = new_section("News", 200, news_url);
        news_new.max_items = 1;
        let news = runtime.add_section(news_new, START).unwrap();
        assert_eq!(news.id, "news");
        assert_eq!(
            ConfigSettings::load_from(&config_path)
                .unwrap()
                .sections
                .len(),
            1
        );
        let mut sport_new = new_section("Sport", 300, sport_url);
        sport_new.max_items = 1;
        let sport = runtime.add_section(sport_new, START).unwrap();
        assert_eq!(sport.id, "sport");
        runtime.set_page_dwell_seconds(2, START).unwrap();
        runtime.refresh_once_at(1_000).unwrap();

        // Rotation: index(100), news(200), sport(300) each 50 frames.
        assert_eq!(runtime.snapshot_at(START).unwrap().page_number, 100);
        assert_eq!(
            runtime.snapshot_at(START + 50 * FRAME).unwrap().page_number,
            200
        );
        assert_eq!(
            runtime
                .snapshot_at(START + 100 * FRAME)
                .unwrap()
                .page_number,
            300
        );

        // Reorder live while page 200 is active: keep page 200 and elapsed dwell.
        let mid_news = START + 60 * FRAME; // 10 frames into page 200's slot
        assert_eq!(runtime.snapshot_at(mid_news).unwrap().page_number, 200);
        runtime
            .reorder_sections(&["sport".to_owned(), "news".to_owned()], mid_news)
            .unwrap();
        assert_eq!(runtime.snapshot_at(mid_news).unwrap().page_number, 200);
        assert_eq!(
            runtime
                .snapshot_at(mid_news + 39 * FRAME)
                .unwrap()
                .page_number,
            200
        );
        // New order [index, Sport, News]: after News the cycle wraps to index.
        assert_eq!(
            runtime
                .snapshot_at(mid_news + 40 * FRAME)
                .unwrap()
                .page_number,
            100
        );
        assert_eq!(
            runtime
                .snapshot_at(mid_news + 90 * FRAME)
                .unwrap()
                .page_number,
            300
        );

        // Update feed URL/colour and validation errors leave live config intact.
        runtime
            .update_section(
                "news",
                SectionUpdate {
                    feed_url: Some("https://example.com/world.xml".to_owned()),
                    color: Some(telefact_core::TeletextColor::Cyan),
                    ..SectionUpdate::default()
                },
                mid_news,
            )
            .unwrap();
        let loaded = ConfigSettings::load_from(&config_path).unwrap();
        assert_eq!(loaded.sections[1].feed_url, "https://example.com/world.xml");
        assert_eq!(loaded.sections[1].color, telefact_core::TeletextColor::Cyan);
        // Changing news's URL pruned the old news feed from cache and disk.
        let cache = runtime.cache_snapshot().unwrap().cache;
        assert!(cache.get(news_url).is_none());
        assert!(cache.get(sport_url).is_some());
        assert!(FeedCache::load_from(&cache_path)
            .unwrap()
            .get(news_url)
            .is_none());

        assert!(matches!(
            runtime.update_section(
                "news",
                SectionUpdate {
                    feed_url: Some("not a url".to_owned()),
                    ..SectionUpdate::default()
                },
                mid_news,
            ),
            Err(RuntimeError::Admin(AdminError::InvalidFeedUrl))
        ));
        assert_eq!(
            ConfigSettings::load_from(&config_path).unwrap().sections[1].feed_url,
            "https://example.com/world.xml"
        );

        // Disabling removes the section from rotation; removing prunes cache.
        runtime
            .set_section_enabled("sport", false, mid_news)
            .unwrap();
        let loaded = ConfigSettings::load_from(&config_path).unwrap();
        assert!(!loaded.sections[0].enabled);
        assert!(runtime
            .cache_snapshot()
            .unwrap()
            .cache
            .get(sport_url)
            .is_some());
        runtime.remove_section("sport", mid_news).unwrap();
        assert_eq!(
            ConfigSettings::load_from(&config_path)
                .unwrap()
                .sections
                .len(),
            1
        );
        assert!(runtime
            .cache_snapshot()
            .unwrap()
            .cache
            .get(sport_url)
            .is_none());
        assert!(FeedCache::load_from(&cache_path)
            .unwrap()
            .get(sport_url)
            .is_none());

        // Disabling index leaves story slots only.
        runtime.set_include_index(false, mid_news).unwrap();
        let snap = runtime.snapshot_at(mid_news).unwrap();
        assert_eq!(snap.page_number, 200);

        let _ = fs::remove_file(&cache_path);
        let _ = fs::remove_file(&config_path);
    }

    #[test]
    fn new_runtime_loads_saved_config_and_cache_and_prunes_stale_urls() {
        let config_path = temp_path("load-config");
        let cache_path = temp_path("load-cache");
        let keep_url = "https://example.com/keep.xml";
        let stale_url = "https://example.com/stale.xml";

        let config = ConfigSettings {
            sections: vec![SectionConfig {
                id: "keep".to_owned(),
                label: "Keep".to_owned(),
                page: 200,
                feed_url: keep_url.to_owned(),
                enabled: true,
                ..SectionConfig::default()
            }],
            ..ConfigSettings::default()
        };
        config.save_to(&config_path).unwrap();
        let mut cache = FeedCache::new();
        cache.record_success(keep_url, feed("Keep", &["Keep Story"]), 500);
        cache.record_success(stale_url, feed("Stale", &["Stale Story"]), 500);
        cache.save_to(&cache_path).unwrap();

        let loaded_config = ConfigSettings::load_from(&config_path).unwrap();
        let runtime = BroadcastRuntime::new(
            loaded_config,
            Some(config_path.clone()),
            Some(cache_path.clone()),
            Arc::new(MapFetcher::new(Vec::new())),
            START,
        )
        .unwrap();
        let snapshot = runtime.cache_snapshot().unwrap();
        assert!(snapshot.cache.get(keep_url).is_some());
        assert!(snapshot.cache.get(stale_url).is_none());
        assert!(FeedCache::load_from(&cache_path)
            .unwrap()
            .get(stale_url)
            .is_none());

        assert_eq!(runtime.snapshot_at(START).unwrap().page_number, 100);
        runtime.set_page_dwell_seconds(2, START).unwrap();
        assert_eq!(
            runtime.snapshot_at(START + 50 * FRAME).unwrap().page_number,
            200
        );

        let _ = fs::remove_file(&cache_path);
        let _ = fs::remove_file(&config_path);
    }

    #[test]
    fn background_worker_refreshes_and_shuts_down_cleanly() {
        let fetcher = Arc::new(MapFetcher::new(vec![(
            "https://example.com/news.xml",
            Ok(feed("News", &["Worker Story"])),
        )]));
        let runtime =
            BroadcastRuntime::new(ConfigSettings::default(), None, None, fetcher, START).unwrap();
        runtime
            .add_section(
                new_section("News", 200, "https://example.com/news.xml"),
                START,
            )
            .unwrap();
        let handle = runtime.spawn_worker(Duration::from_millis(10));
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if runtime
                .cache_snapshot()
                .unwrap()
                .cache
                .get("https://example.com/news.xml")
                .is_some()
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "worker did not refresh the feed in time"
            );
            thread::sleep(Duration::from_millis(5));
        }
        handle.shutdown();
        assert!(runtime
            .cache_snapshot()
            .unwrap()
            .cache
            .get("https://example.com/news.xml")
            .is_some());
    }
}
