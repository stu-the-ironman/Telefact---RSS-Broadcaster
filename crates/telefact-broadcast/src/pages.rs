//! Page assembly for the broadcast rotation.
//!
//! Builds a library keyed by page number from the current config and the
//! timestamped feed cache:
//! - the index page (template front page from section labels + latest
//!   headlines, or a clear standby placeholder when nothing is configured),
//! - one story page per rotation slot (`max_items`) for every enabled section
//!   with a feed URL, using clean wrapped yellow-on-black RSS story pages,
//! - placeholder pages for feeds that have not loaded yet or story slots the
//!   feed does not fill.

use std::collections::BTreeMap;
use telefact_core::charset::{encode_text, NationalOption};
use telefact_core::grid::GRID_COLS;
use telefact_core::page::wrap_text;
use telefact_core::rotation::RotationSlot;
use telefact_core::templates::{build_index, IndexSection};
pub use telefact_core::SERVICE_NAME;
use telefact_core::{
    feed_to_pages_limited, ConfigSettings, ContentLine, FeedCache, SectionConfig, TeletextColor,
    TeletextPage,
};
const TEXT_WIDTH: usize = GRID_COLS - 2;

/// Pages for the latest config/cache snapshot plus a fallback standby page.
#[derive(Debug, Clone)]
pub struct PageLibrary {
    pages: BTreeMap<u16, TeletextPage>,
    standby: TeletextPage,
}

impl PageLibrary {
    /// Resolve the page for a rotation slot by page number, falling back to
    /// the standby page if the slot has no assembled page.
    pub fn page_for_slot(&self, slot: &RotationSlot) -> &TeletextPage {
        self.pages.get(&slot.page_number).unwrap_or(&self.standby)
    }

    pub fn page(&self, page_number: u16) -> Option<&TeletextPage> {
        self.pages.get(&page_number)
    }

    pub fn standby(&self) -> &TeletextPage {
        &self.standby
    }

    pub fn len(&self) -> usize {
        self.pages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    pub fn page_numbers(&self) -> impl Iterator<Item = u16> + '_ {
        self.pages.keys().copied()
    }
}

/// Build the complete page library for `config` from cached feed data.
pub fn build_page_library(config: &ConfigSettings, cache: &FeedCache) -> PageLibrary {
    let mut pages: BTreeMap<u16, TeletextPage> = BTreeMap::new();
    let active_sections: Vec<&SectionConfig> = config
        .sections
        .iter()
        .filter(|section| section.enabled && !section.feed_url.trim().is_empty())
        .collect();

    let index_number = config.rotation.index_page;
    let index_sections: Vec<IndexSection> = active_sections
        .iter()
        .map(|section| {
            let headline = match cache.get(&section.feed_url) {
                Some(entry) => entry
                    .feed
                    .items
                    .iter()
                    .find(|item| !item.title.trim().is_empty())
                    .map(|item| item.title.clone())
                    .unwrap_or_else(|| "NO STORIES IN FEED".to_owned()),
                None => "AWAITING FEED UPDATE".to_owned(),
            };
            IndexSection::new(&section.label, section.page, &headline)
        })
        .collect();
    let index_page = if index_sections.is_empty() {
        index_placeholder(index_number)
    } else {
        build_index(&index_sections, index_number)
            .into_iter()
            .next()
            .unwrap_or_else(|| index_placeholder(index_number))
    };
    pages.insert(index_number, index_page);

    for section in &active_sections {
        let cached = cache.get(&section.feed_url);
        let story_pages: Vec<TeletextPage> = cached
            .map(|entry| feed_to_pages_limited(&entry.feed, section.page, section.max_items))
            .unwrap_or_default();

        for offset in 0..section.max_items {
            let page_number = section.page.saturating_add(offset as u16);
            let page = match (story_pages.get(offset), cached) {
                (Some(page), _) => page.clone(),
                (None, Some(entry)) => {
                    no_story_placeholder(page_number, section, &entry.feed.title)
                }
                (None, None) => awaiting_feed_placeholder(page_number, section),
            };
            pages.insert(page_number, page);
        }
    }

    PageLibrary {
        pages,
        standby: standby_page(index_number),
    }
}

fn g0_upper(text: &str) -> String {
    encode_text(&text.to_uppercase(), NationalOption::English)
}

fn g0(text: &str) -> String {
    encode_text(text, NationalOption::English)
}

fn content_page(
    page_number: u16,
    label: &str,
    title_lines: &[String],
    body_lines: &[(String, TeletextColor)],
) -> TeletextPage {
    let mut content: Vec<ContentLine> = Vec::new();
    for line in title_lines {
        content.push(ContentLine::new(line, TeletextColor::Yellow));
    }
    content.push(ContentLine::new("", TeletextColor::White));
    for (line, color) in body_lines {
        content.push(ContentLine::new(line, *color));
    }
    TeletextPage::new(page_number, 1, SERVICE_NAME, label, content)
}

fn wrapped(text: &str) -> Vec<String> {
    wrap_text(&g0(text), TEXT_WIDTH)
}

fn encoded_wrapped_upper(text: &str) -> Vec<String> {
    wrap_text(&g0_upper(text), TEXT_WIDTH)
}

fn index_placeholder(page_number: u16) -> TeletextPage {
    content_page(
        page_number,
        "INDEX",
        &[g0("TELEFACT")],
        &[
            (g0("No sections are configured."), TeletextColor::Cyan),
            (g0("Add an RSS feed to begin."), TeletextColor::White),
        ],
    )
}

fn standby_page(page_number: u16) -> TeletextPage {
    content_page(
        page_number,
        "STANDBY",
        &[g0("TELETEXT SERVICE")],
        &[
            (g0("No pages in rotation."), TeletextColor::Cyan),
            (g0("Check the section settings."), TeletextColor::White),
        ],
    )
}

fn awaiting_feed_placeholder(page_number: u16, section: &SectionConfig) -> TeletextPage {
    let mut body = vec![
        (
            g0("Waiting for the first feed update."),
            TeletextColor::Cyan,
        ),
        (
            g0("The last good feed is kept on errors."),
            TeletextColor::White,
        ),
    ];
    for line in wrapped(&section.feed_url) {
        body.push((line, TeletextColor::White));
    }
    content_page(
        page_number,
        &section.label,
        &encoded_wrapped_upper(&section.label),
        &body,
    )
}

fn no_story_placeholder(
    page_number: u16,
    section: &SectionConfig,
    feed_title: &str,
) -> TeletextPage {
    let mut body = vec![
        (g0("No story on this page yet."), TeletextColor::Cyan),
        (g0("The feed has fewer items."), TeletextColor::White),
    ];
    let title = feed_title.trim();
    if !title.is_empty() {
        for line in wrap_text(title, TEXT_WIDTH) {
            body.push((line, TeletextColor::White));
        }
    }
    content_page(
        page_number,
        &section.label,
        &encoded_wrapped_upper(&section.label),
        &body,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use telefact_core::{RssFeed, RssItem};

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

    fn section(id: &str, label: &str, page: u16, max_items: usize) -> SectionConfig {
        SectionConfig {
            id: id.to_owned(),
            label: label.to_owned(),
            page,
            feed_url: format!("https://example.com/{id}.xml"),
            enabled: true,
            max_items,
            ..SectionConfig::default()
        }
    }

    fn config() -> ConfigSettings {
        ConfigSettings {
            sections: vec![
                section("news", "News", 200, 3),
                section("sport", "Sport", 300, 2),
            ],
            ..ConfigSettings::default()
        }
    }

    fn row_text(page: &TeletextPage, row: usize) -> String {
        page.body_rows()[row]
            .iter()
            .map(|cell| cell.glyph as char)
            .collect()
    }

    #[test]
    fn builds_index_and_story_pages_for_cached_feeds() {
        let config = config();
        let mut cache = FeedCache::new();
        cache.record_success(
            "https://example.com/news.xml",
            feed("News Feed", &["First News", "Second News"]),
            1_000,
        );
        let library = build_page_library(&config, &cache);

        assert!(library.page(100).is_some());
        assert!(library.page(200).is_some());
        assert!(library.page(201).is_some());
        assert!(library.page(202).is_some());
        assert!(library.page(300).is_some());
        assert!(library.page(301).is_some());

        let index = library.page(100).unwrap();
        let index_text: String = index
            .body_rows()
            .iter()
            .flat_map(|row| row.iter().map(|cell| cell.glyph as char))
            .collect();
        assert!(index_text.contains("FIRST NEWS"));
        assert!(index_text.contains("AWAITING FEED UPDATE"));

        let story = library.page(200).unwrap();
        assert_eq!(story.service_name, SERVICE_NAME);
        assert!(row_text(story, 0).starts_with("First News"));
        assert_eq!(story.body_rows()[0][0].fg, TeletextColor::Yellow);
        assert!(row_text(story, 2).starts_with("Body text"));
        assert_eq!(story.body_rows()[2][0].fg, TeletextColor::Cyan);

        let second = library.page(201).unwrap();
        assert!(row_text(second, 0).starts_with("Second News"));
    }

    #[test]
    fn missing_feed_gets_clear_placeholder_pages_for_every_slot() {
        let config = config();
        let cache = FeedCache::new();
        let library = build_page_library(&config, &cache);

        for page in [200, 201, 202] {
            let placeholder = library.page(page).unwrap();
            assert_eq!(placeholder.page_number, page);
            let text = row_text(placeholder, 0);
            assert!(text.starts_with("NEWS"));
            assert_eq!(placeholder.body_rows()[0][0].fg, TeletextColor::Yellow);
            assert!(row_text(placeholder, 2).starts_with("Waiting for the first feed"));
            assert!(row_text(placeholder, 4).contains("example.com/news.xml"));
        }
        for page in [300, 301] {
            let placeholder = library.page(page).unwrap();
            assert!(row_text(placeholder, 0).starts_with("SPORT"));
        }
    }

    #[test]
    fn slots_beyond_feed_items_get_placeholder_pages() {
        let config = config();
        let mut cache = FeedCache::new();
        cache.record_success(
            "https://example.com/news.xml",
            feed("News Feed", &["Only One"]),
            1_000,
        );
        let library = build_page_library(&config, &cache);
        assert!(row_text(library.page(200).unwrap(), 0).starts_with("Only One"));

        let placeholder = library.page(201).unwrap();
        assert!(row_text(placeholder, 0).starts_with("NEWS"));
        assert!(row_text(placeholder, 2).starts_with("No story on this page yet"));
        assert!(row_text(placeholder, 4).starts_with("News Feed"));
    }

    #[test]
    fn empty_feed_uses_core_message_and_placeholders() {
        let config = config();
        let mut cache = FeedCache::new();
        cache.record_success(
            "https://example.com/news.xml",
            feed("News Feed", &[]),
            1_000,
        );
        let library = build_page_library(&config, &cache);
        assert!(row_text(library.page(200).unwrap(), 0).starts_with("No items in feed"));
        assert!(row_text(library.page(201).unwrap(), 2).starts_with("No story on this page yet"));
    }

    #[test]
    fn disabled_sections_are_not_assembled_or_indexed() {
        let mut config = config();
        config.sections[0].enabled = false;
        let cache = FeedCache::new();
        let library = build_page_library(&config, &cache);
        assert!(library.page(200).is_none());
        let index_text: String = library
            .page(100)
            .unwrap()
            .body_rows()
            .iter()
            .flat_map(|row| row.iter().map(|cell| cell.glyph as char))
            .collect();
        assert!(!index_text.contains("NEWS"));
        assert!(index_text.contains("AWAITING FEED UPDATE"));
    }

    #[test]
    fn empty_config_builds_index_placeholder_and_standby() {
        let mut config = ConfigSettings::default();
        config.rotation.include_index = false;
        let library = build_page_library(&config, &FeedCache::new());
        assert!(row_text(library.page(100).unwrap(), 0).starts_with("TELEFACT"));
        assert!(row_text(library.page(100).unwrap(), 2).starts_with("No sections are configured"));

        let slot = RotationSlot {
            section_id: None,
            label: "MISSING".to_owned(),
            page_number: 777,
            dwell_seconds: 10,
        };
        let fallback = library.page_for_slot(&slot);
        assert!(row_text(fallback, 0).starts_with("TELETEXT SERVICE"));
        assert!(row_text(fallback, 2).starts_with("No pages in rotation"));
    }

    #[test]
    fn placeholder_labels_are_g0_encoded_for_non_ascii_names() {
        let mut config = config();
        config.sections = vec![section("money", "£ Markets — Café", 400, 1)];
        let library = build_page_library(&config, &FeedCache::new());
        let placeholder = library.page(400).unwrap();
        let body = placeholder.body_rows();
        // G0-encoded text only ever contains one cell per char in 0x20-0x7F.
        assert!(body
            .iter()
            .flat_map(|row| row.iter())
            .all(|cell| (0x20..=0x7f).contains(&cell.glyph)));
        assert!(row_text(placeholder, 0).contains('#'));
    }
}
