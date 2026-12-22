pub mod admin;
pub mod chrome;
pub mod color;
pub mod config;
pub mod grid;
pub mod page;
pub mod rotation;
#[cfg(feature = "rss")]
pub mod rss;
pub mod templates;

pub use color::{ColorRgb, TeletextColor};
pub use config::{
    BroadcastSettings, ConfigSettings, EffectSettings, RotationSettings, SectionConfig,
};
pub use grid::{
    blank_row, fill_bg, mosaic_pattern, parse_tti_line, parse_wst_line, put_run, Cell, Row,
    GRID_COLS, PAGE_BODY_ROWS, SCREEN_ROWS,
};
pub use page::{
    is_valid_page_number, wrap_text, BoxPanel, ContentLine, TeletextPage, MAX_PAGE_NUMBER,
    MIN_PAGE_NUMBER,
};

#[cfg(feature = "rss")]
pub use rss::{feed_to_pages, feed_to_pages_limited, fetch_feed, parse_rss, RssFeed, RssItem};
