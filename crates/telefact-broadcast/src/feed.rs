use std::collections::BTreeMap;
use telefact_core::{RssFeed, SectionConfig};

/// Network-independent feed source used by the refresh worker and tests.
pub trait FeedFetcher: Send + Sync {
    fn fetch(&self, url: &str) -> Result<RssFeed, String>;
}

/// Production fetcher backed by `telefact_core::rss::fetch_feed`.
#[derive(Debug, Default, Clone, Copy)]
pub struct HttpFeedFetcher;

impl FeedFetcher for HttpFeedFetcher {
    fn fetch(&self, url: &str) -> Result<RssFeed, String> {
        telefact_core::rss::fetch_feed(url)
    }
}

/// Result of applying one fetch attempt to the timestamped cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshOutcome {
    Updated {
        url: String,
    },
    FailedKeptLastGood {
        url: String,
        error: String,
    },
    FailedNoCache {
        url: String,
        error: String,
        retry_at: u64,
    },
}

impl RefreshOutcome {
    pub fn url(&self) -> &str {
        match self {
            Self::Updated { url }
            | Self::FailedKeptLastGood { url, .. }
            | Self::FailedNoCache { url, .. } => url,
        }
    }
}

/// Coordinates refresh pacing around `FeedCache`.
///
/// Feeds with a last-good cache entry are paced by the cache's `attempted_at`
/// through `due_sections_for_refresh`. Feeds that have never succeeded have no
/// cache entry to timestamp (the core deliberately does not store a cache
/// entry without a feed), so this coordinator keeps an in-memory retry-after
/// map using the section's refresh interval. A restart may retry such a feed
/// immediately; successful or previously cached feeds retain exact persisted
/// timestamps.
#[derive(Debug, Default, Clone)]
pub struct RefreshCoordinator {
    retry_after: BTreeMap<String, u64>,
}

impl RefreshCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop retry pacing for URLs that are no longer configured.
    pub fn retain_urls<'a>(&mut self, urls: impl IntoIterator<Item = &'a str>) {
        let keep: std::collections::BTreeSet<&str> = urls.into_iter().collect();
        self.retry_after
            .retain(|url, _| keep.contains(url.as_str()));
    }

    /// Enabled sections whose feed should be attempted at `now`.
    ///
    /// Owned section snapshots are returned so network calls can happen
    /// without holding the shared runtime lock.
    pub fn due_sections(
        &mut self,
        config: &telefact_core::ConfigSettings,
        cache: &telefact_core::FeedCache,
        now: u64,
    ) -> Vec<SectionConfig> {
        self.retain_urls(
            config
                .sections
                .iter()
                .map(|section| section.feed_url.as_str())
                .filter(|url| !url.trim().is_empty()),
        );
        telefact_core::due_sections_for_refresh(config, cache, now)
            .into_iter()
            .filter(|section| {
                self.retry_after
                    .get(&section.feed_url)
                    .is_none_or(|retry_at| now >= *retry_at)
            })
            .cloned()
            .collect()
    }

    /// Apply a fetch result using the explicit timestamp captured when the
    /// attempt completed.
    pub fn apply_result(
        &mut self,
        section: &SectionConfig,
        result: Result<RssFeed, String>,
        cache: &mut telefact_core::FeedCache,
        attempt_now: u64,
    ) -> RefreshOutcome {
        let url = section.feed_url.clone();
        match result {
            Ok(feed) => {
                cache.record_success(&url, feed, attempt_now);
                self.retry_after.remove(&url);
                RefreshOutcome::Updated { url }
            }
            Err(error) => {
                if cache.record_failure(&url, attempt_now, error.clone()) {
                    RefreshOutcome::FailedKeptLastGood { url, error }
                } else {
                    let interval_secs = u64::from(section.refresh_interval_minutes.max(1)) * 60;
                    let retry_at = attempt_now.saturating_add(interval_secs);
                    self.retry_after.insert(url.clone(), retry_at);
                    RefreshOutcome::FailedNoCache {
                        url,
                        error,
                        retry_at,
                    }
                }
            }
        }
    }

    /// Perform one deterministic refresh batch with a shared explicit `now`.
    ///
    /// Production code can call `due_sections` / `apply_result` around each
    /// network call to timestamp each attempt at completion.
    pub fn refresh_due(
        &mut self,
        config: &telefact_core::ConfigSettings,
        cache: &mut telefact_core::FeedCache,
        fetcher: &dyn FeedFetcher,
        now: u64,
    ) -> Vec<RefreshOutcome> {
        let due = self.due_sections(config, cache, now);
        cache.retain_urls(
            config
                .sections
                .iter()
                .map(|section| section.feed_url.as_str())
                .filter(|url| !url.trim().is_empty()),
        );
        let mut outcomes = Vec::with_capacity(due.len());
        for section in &due {
            let result = fetcher.fetch(&section.feed_url);
            outcomes.push(self.apply_result(section, result, cache, now));
        }
        outcomes
    }
}

/// Prune cached feeds that are no longer referenced by any configured section.
pub fn retain_configured_feeds(
    config: &telefact_core::ConfigSettings,
    cache: &mut telefact_core::FeedCache,
) {
    cache.retain_urls(
        config
            .sections
            .iter()
            .map(|section| section.feed_url.as_str())
            .filter(|url| !url.trim().is_empty()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use telefact_core::{ConfigSettings, FeedCache, RssItem};

    fn feed(title: &str) -> RssFeed {
        RssFeed {
            title: title.to_owned(),
            items: vec![RssItem {
                title: "Story".to_owned(),
                description: "Body".to_owned(),
                link: String::new(),
            }],
        }
    }

    fn section(id: &str, url: &str, refresh_minutes: u32) -> SectionConfig {
        SectionConfig {
            id: id.to_owned(),
            label: "News".to_owned(),
            page: 200,
            feed_url: url.to_owned(),
            enabled: true,
            refresh_interval_minutes: refresh_minutes,
            ..SectionConfig::default()
        }
    }

    struct MapFetcher {
        results: Mutex<BTreeMap<String, Result<RssFeed, String>>>,
    }

    impl FeedFetcher for MapFetcher {
        fn fetch(&self, url: &str) -> Result<RssFeed, String> {
            self.results
                .lock()
                .unwrap()
                .get(url)
                .cloned()
                .unwrap_or_else(|| Err("missing fixture".to_owned()))
        }
    }

    #[test]
    fn successful_refresh_timestamps_and_persists_last_good() {
        let config = ConfigSettings {
            sections: vec![section("news", "https://example.com/news.xml", 5)],
            ..ConfigSettings::default()
        };
        let mut cache = FeedCache::new();
        let fetcher = MapFetcher {
            results: Mutex::new(BTreeMap::from([(
                "https://example.com/news.xml".to_owned(),
                Ok(feed("News")),
            )])),
        };
        let mut coordinator = RefreshCoordinator::new();

        let outcomes = coordinator.refresh_due(&config, &mut cache, &fetcher, 1_000);
        assert_eq!(
            outcomes,
            vec![RefreshOutcome::Updated {
                url: "https://example.com/news.xml".to_owned()
            }]
        );
        let entry = cache.get("https://example.com/news.xml").unwrap();
        assert_eq!(entry.fetched_at, 1_000);
        assert_eq!(entry.attempted_at, 1_000);
        assert!(entry.last_error.is_none());

        let outcomes = coordinator.refresh_due(&config, &mut cache, &fetcher, 1_100);
        assert!(outcomes.is_empty(), "refresh interval is not due yet");
    }

    #[test]
    fn failed_refresh_keeps_last_good_and_uses_attempt_timestamp() {
        let mut config = ConfigSettings::default();
        let url = "https://example.com/news.xml";
        config.sections = vec![section("news", url, 5)];
        let mut cache = FeedCache::new();
        cache.record_success(url, feed("Last Good"), 1_000);
        let fetcher = MapFetcher {
            results: Mutex::new(BTreeMap::from([(
                url.to_owned(),
                Err("HTTP 503".to_owned()),
            )])),
        };
        let mut coordinator = RefreshCoordinator::new();

        let outcomes = coordinator.refresh_due(&config, &mut cache, &fetcher, 1_300);
        assert_eq!(
            outcomes,
            vec![RefreshOutcome::FailedKeptLastGood {
                url: url.to_owned(),
                error: "HTTP 503".to_owned(),
            }]
        );
        let entry = cache.get(url).unwrap();
        assert_eq!(entry.fetched_at, 1_000);
        assert_eq!(entry.attempted_at, 1_300);
        assert_eq!(entry.last_error.as_deref(), Some("HTTP 503"));
        assert_eq!(entry.feed.title, "Last Good");

        let outcomes = coordinator.refresh_due(&config, &mut cache, &fetcher, 1_599);
        assert!(outcomes.is_empty(), "retry is paced from attempted_at");
        let outcomes = coordinator.refresh_due(&config, &mut cache, &fetcher, 1_600);
        assert_eq!(outcomes.len(), 1);
    }

    #[test]
    fn never_successful_feed_retries_are_paced_by_section_interval() {
        let mut config = ConfigSettings::default();
        let url = "https://example.com/broken.xml";
        config.sections = vec![section("broken", url, 5)];
        let mut cache = FeedCache::new();
        let fetcher = MapFetcher {
            results: Mutex::new(BTreeMap::from([(
                url.to_owned(),
                Err("DNS failure".to_owned()),
            )])),
        };
        let mut coordinator = RefreshCoordinator::new();

        let outcomes = coordinator.refresh_due(&config, &mut cache, &fetcher, 1_000);
        assert_eq!(
            outcomes,
            vec![RefreshOutcome::FailedNoCache {
                url: url.to_owned(),
                error: "DNS failure".to_owned(),
                retry_at: 1_300,
            }]
        );
        assert!(cache.get(url).is_none(), "no last-good feed exists yet");

        assert!(coordinator
            .refresh_due(&config, &mut cache, &fetcher, 1_299)
            .is_empty());
        let outcomes = coordinator.refresh_due(&config, &mut cache, &fetcher, 1_300);
        assert_eq!(outcomes.len(), 1);
    }

    #[test]
    fn due_sections_only_include_enabled_uncached_and_retry_due() {
        let mut config = ConfigSettings {
            sections: vec![
                section("news", "https://example.com/news.xml", 5),
                section("sport", "https://example.com/sport.xml", 10),
            ],
            ..ConfigSettings::default()
        };
        let fetcher = MapFetcher {
            results: Mutex::new(BTreeMap::from([
                ("https://example.com/news.xml".to_owned(), Ok(feed("News"))),
                (
                    "https://example.com/sport.xml".to_owned(),
                    Ok(feed("Sport")),
                ),
            ])),
        };
        let mut cache = FeedCache::new();
        let mut coordinator = RefreshCoordinator::new();
        let outcomes = coordinator.refresh_due(&config, &mut cache, &fetcher, 1_000);
        assert_eq!(outcomes.len(), 2);

        let due = coordinator.due_sections(&config, &cache, 1_300);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, "news");

        config.sections[1].enabled = false;
        let due = coordinator.due_sections(&config, &cache, 2_000);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, "news");
    }

    #[test]
    fn removed_urls_are_pruned_from_cache_and_retry_state() {
        let mut config = ConfigSettings {
            sections: vec![
                section("news", "https://example.com/news.xml", 5),
                section("broken", "https://example.com/broken.xml", 5),
            ],
            ..ConfigSettings::default()
        };
        let mut cache = FeedCache::new();
        cache.record_success("https://example.com/news.xml", feed("News"), 1_000);
        cache.record_success("https://example.com/broken.xml", feed("Old"), 1_000);
        let mut coordinator = RefreshCoordinator::new();
        coordinator
            .retry_after
            .insert("https://example.com/broken.xml".to_owned(), 2_000);

        config.sections.retain(|item| item.id == "news");
        retain_configured_feeds(&config, &mut cache);
        coordinator.retain_urls(config.sections.iter().map(|item| item.feed_url.as_str()));

        assert!(cache.get("https://example.com/news.xml").is_some());
        assert!(cache.get("https://example.com/broken.xml").is_none());
        assert!(coordinator.retry_after.is_empty());
    }
}
