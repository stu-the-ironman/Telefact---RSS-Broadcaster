//! Timestamped feed cache with explicit-time refresh decisions.
//!
//! All timestamps are Unix seconds supplied by the caller (`now`), keeping
//! scheduling deterministic and testable. Failed refreshes keep the last good
//! feed and update `attempted_at` / `last_error` so retries are paced by the
//! section refresh interval instead of hammering a failing endpoint.

use crate::config::{ConfigSettings, SectionConfig};
use crate::rss::RssFeed;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use thiserror::Error;

pub const CURRENT_CACHE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("failed to read or write feed cache: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to parse or serialise feed cache: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FeedCacheEntry {
    pub url: String,
    /// Last successfully fetched feed (kept as last-good fallback on errors).
    pub feed: RssFeed,
    /// Unix seconds of the last successful fetch.
    pub fetched_at: u64,
    /// Unix seconds of the most recent fetch attempt (success or failure).
    pub attempted_at: u64,
    /// Error from the most recent attempt, cleared on success.
    #[serde(default)]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct FeedCache {
    pub schema_version: u32,
    pub entries: BTreeMap<String, FeedCacheEntry>,
}

impl Default for FeedCache {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_CACHE_SCHEMA_VERSION,
            entries: BTreeMap::new(),
        }
    }
}

impl FeedCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, url: &str) -> Option<&FeedCacheEntry> {
        self.entries.get(url)
    }

    pub fn get_mut(&mut self, url: &str) -> Option<&mut FeedCacheEntry> {
        self.entries.get_mut(url)
    }

    pub fn contains(&self, url: &str) -> bool {
        self.entries.contains_key(url)
    }

    /// Store a successful fetch at `now`, clearing any previous error.
    pub fn record_success(&mut self, url: &str, feed: RssFeed, now: u64) {
        self.entries.insert(
            url.to_owned(),
            FeedCacheEntry {
                url: url.to_owned(),
                feed,
                fetched_at: now,
                attempted_at: now,
                last_error: None,
            },
        );
    }

    /// Record a failed attempt at `now`.
    ///
    /// If a last-good entry exists it is preserved and the error is recorded.
    /// Returns `false` when there is no cached feed for `url` to keep.
    pub fn record_failure(&mut self, url: &str, now: u64, error: impl Into<String>) -> bool {
        if let Some(entry) = self.entries.get_mut(url) {
            entry.attempted_at = now;
            entry.last_error = Some(error.into());
            true
        } else {
            false
        }
    }

    pub fn remove(&mut self, url: &str) -> Option<FeedCacheEntry> {
        self.entries.remove(url)
    }

    /// Seconds since the last successful fetch, or `None` if never fetched.
    pub fn age_secs(&self, url: &str, now: u64) -> Option<u64> {
        self.entries
            .get(url)
            .map(|entry| now.saturating_sub(entry.fetched_at))
    }

    /// Age of the cached content from `attempted_at` (retry pacing).
    pub fn since_attempt_secs(&self, url: &str, now: u64) -> Option<u64> {
        self.entries
            .get(url)
            .map(|entry| now.saturating_sub(entry.attempted_at))
    }

    /// Content is stale when absent or older than `max_age_secs`.
    pub fn is_stale(&self, url: &str, now: u64, max_age_secs: u64) -> bool {
        match self.age_secs(url, now) {
            Some(age) => age >= max_age_secs,
            None => true,
        }
    }

    /// Whether a refresh should be attempted at `now`, paced by the last
    /// attempt (success or failure) so errors do not cause hot retry loops.
    pub fn is_refresh_due(&self, url: &str, now: u64, interval_secs: u64) -> bool {
        match self.since_attempt_secs(url, now) {
            Some(elapsed) => elapsed >= interval_secs,
            None => true,
        }
    }

    /// Unix seconds at which the next attempt becomes due for `url`.
    pub fn next_refresh_at(&self, url: &str, interval_secs: u64) -> Option<u64> {
        self.entries
            .get(url)
            .map(|entry| entry.attempted_at.saturating_add(interval_secs))
    }

    /// Drop entries whose URL is no longer present in `urls`.
    pub fn retain_urls<'a>(&mut self, urls: impl IntoIterator<Item = &'a str>) {
        let keep: std::collections::BTreeSet<&str> = urls.into_iter().collect();
        self.entries.retain(|url, _| keep.contains(url.as_str()));
    }

    pub fn to_json_string(&self) -> Result<String, CacheError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn from_json_str(json: &str) -> Result<Self, CacheError> {
        let mut cache: FeedCache = serde_json::from_str(json)?;
        cache.schema_version = CURRENT_CACHE_SCHEMA_VERSION;
        Ok(cache)
    }

    pub fn load_from(path: &Path) -> Result<Self, CacheError> {
        let data = std::fs::read_to_string(path)?;
        Self::from_json_str(&data)
    }

    /// Atomically write the cache to `path` (temp file + replace).
    pub fn save_to(&self, path: &Path) -> Result<(), CacheError> {
        let json = self.to_json_string()?;
        let parent = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "feed-cache.json".to_owned());
        let tmp_path = parent.join(format!(".{file_name}.{}.tmp", std::process::id()));
        std::fs::write(&tmp_path, json)?;
        if let Err(err) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err.into());
        }
        Ok(())
    }
}

/// Enabled sections whose feed should be (re)fetched at `now`.
pub fn due_sections_for_refresh<'a>(
    config: &'a ConfigSettings,
    cache: &FeedCache,
    now: u64,
) -> Vec<&'a SectionConfig> {
    config
        .sections
        .iter()
        .filter(|section| section.enabled && !section.feed_url.trim().is_empty())
        .filter(|section| {
            let interval_secs = u64::from(section.refresh_interval_minutes.max(1)) * 60;
            cache.is_refresh_due(&section.feed_url, now, interval_secs)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rss::RssItem;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn feed(title: &str) -> RssFeed {
        RssFeed {
            title: title.to_owned(),
            items: vec![RssItem {
                title: "Item".to_owned(),
                description: "Desc".to_owned(),
                link: String::new(),
            }],
        }
    }

    fn temp_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "telefact-cache-{name}-{}-{nanos}.json",
            std::process::id()
        ))
    }

    #[test]
    fn record_success_stores_timestamps_and_feed() {
        let mut cache = FeedCache::new();
        assert!(cache.is_empty());
        cache.record_success("https://example.com/rss", feed("A"), 1_000);
        let entry = cache.get("https://example.com/rss").unwrap();
        assert_eq!(entry.fetched_at, 1_000);
        assert_eq!(entry.attempted_at, 1_000);
        assert!(entry.last_error.is_none());
        assert_eq!(entry.feed.title, "A");
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn failed_refresh_keeps_last_good_feed() {
        let mut cache = FeedCache::new();
        let url = "https://example.com/rss";
        cache.record_success(url, feed("Good"), 1_000);
        assert!(cache.record_failure(url, 1_300, "HTTP 503"));

        let entry = cache.get(url).unwrap();
        assert_eq!(entry.fetched_at, 1_000);
        assert_eq!(entry.attempted_at, 1_300);
        assert_eq!(entry.last_error.as_deref(), Some("HTTP 503"));
        assert_eq!(entry.feed.title, "Good");
        assert_eq!(cache.age_secs(url, 1_300), Some(300));
        assert_eq!(cache.since_attempt_secs(url, 1_300), Some(0));
    }

    #[test]
    fn failure_without_cached_feed_is_not_stored() {
        let mut cache = FeedCache::new();
        assert!(!cache.record_failure("https://missing.example/rss", 100, "timeout"));
        assert!(cache.is_empty());
    }

    #[test]
    fn staleness_and_refresh_due_use_explicit_now() {
        let mut cache = FeedCache::new();
        let url = "https://example.com/rss";
        assert!(cache.is_stale(url, 500, 300));
        assert!(cache.is_refresh_due(url, 500, 300));

        cache.record_success(url, feed("A"), 1_000);
        assert!(!cache.is_stale(url, 1_299, 300));
        assert!(cache.is_stale(url, 1_300, 300));
        assert!(!cache.is_refresh_due(url, 1_299, 300));
        assert!(cache.is_refresh_due(url, 1_300, 300));
        assert_eq!(cache.next_refresh_at(url, 300), Some(1_300));
    }

    #[test]
    fn failed_attempt_paces_retries_without_marking_feed_missing() {
        let mut cache = FeedCache::new();
        let url = "https://example.com/rss";
        cache.record_success(url, feed("A"), 1_000);
        cache.record_failure(url, 1_300, "boom");
        assert!(!cache.is_refresh_due(url, 1_599, 300));
        assert!(cache.is_refresh_due(url, 1_600, 300));
        assert_eq!(cache.age_secs(url, 1_600), Some(600));
    }

    #[test]
    fn due_sections_respect_enabled_interval_and_cache_state() {
        let config = ConfigSettings {
            sections: vec![
                SectionConfig {
                    id: "news".to_owned(),
                    label: "News".to_owned(),
                    page: 200,
                    feed_url: "https://example.com/news".to_owned(),
                    enabled: true,
                    refresh_interval_minutes: 5,
                    ..SectionConfig::default()
                },
                SectionConfig {
                    id: "sport".to_owned(),
                    label: "Sport".to_owned(),
                    page: 300,
                    feed_url: "https://example.com/sport".to_owned(),
                    enabled: true,
                    refresh_interval_minutes: 10,
                    ..SectionConfig::default()
                },
                SectionConfig {
                    id: "off".to_owned(),
                    label: "Off".to_owned(),
                    page: 400,
                    feed_url: "https://example.com/off".to_owned(),
                    enabled: false,
                    refresh_interval_minutes: 5,
                    ..SectionConfig::default()
                },
            ],
            ..ConfigSettings::default()
        };
        let mut cache = FeedCache::new();
        cache.record_success("https://example.com/news", feed("News"), 1_000);
        cache.record_success("https://example.com/sport", feed("Sport"), 1_000);

        let due = due_sections_for_refresh(&config, &cache, 1_299);
        assert!(due.is_empty());

        let due = due_sections_for_refresh(&config, &cache, 1_300);
        let ids: Vec<&str> = due.iter().map(|section| section.id.as_str()).collect();
        assert_eq!(ids, vec!["news"]);

        let due = due_sections_for_refresh(&config, &cache, 1_600);
        let ids: Vec<&str> = due.iter().map(|section| section.id.as_str()).collect();
        assert_eq!(ids, vec!["news", "sport"]);
        assert!(due.iter().all(|section| section.enabled));
    }

    #[test]
    fn cache_round_trips_through_json_and_file() {
        let mut cache = FeedCache::new();
        cache.record_success("https://example.com/rss", feed("A"), 1_000);
        let json = cache.to_json_string().unwrap();
        let parsed = FeedCache::from_json_str(&json).unwrap();
        assert_eq!(parsed, cache);

        let path = temp_path("round-trip");
        cache.save_to(&path).unwrap();
        let loaded = FeedCache::load_from(&path).unwrap();
        assert_eq!(loaded, cache);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn retain_urls_prunes_removed_sections() {
        let mut cache = FeedCache::new();
        cache.record_success("https://a.example/rss", feed("A"), 1);
        cache.record_success("https://b.example/rss", feed("B"), 1);
        cache.retain_urls(["https://b.example/rss"]);
        assert_eq!(cache.len(), 1);
        assert!(cache.contains("https://b.example/rss"));
        assert!(!cache.contains("https://a.example/rss"));
    }
}
