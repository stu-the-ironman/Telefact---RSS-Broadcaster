pub mod admin;
#[cfg(feature = "rss")]
pub mod cache;
pub mod charset;
pub mod chrome;
pub mod color;
pub mod config;
pub mod grid;
pub mod page;
pub mod rotation;
#[cfg(feature = "rss")]
pub mod rss;
pub mod templates;
pub mod text;
pub mod timing;

pub use charset::{encode_glyph, encode_text, latin_g0_char, NationalOption};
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
    MIN_PAGE_NUMBER, SERVICE_NAME,
};
pub use text::{
    clean_feed_text, collapse_whitespace, decode_html_entities, sanitize_feed_text, strip_html_tags,
};
pub use timing::{
    build_slot_timeline, format_timestamp_utc, frame_duration_nanos, frame_index_at,
    nanos_to_frames, slot_at_frame, slot_at_time, unix_nanos_now, unix_secs_now, FrameClock,
    SlotPosition, SlotSpan,
};

#[cfg(feature = "rss")]
pub use cache::{due_sections_for_refresh, FeedCache, FeedCacheEntry};
#[cfg(feature = "rss")]
pub use rss::{feed_to_pages, feed_to_pages_limited, fetch_feed, parse_rss, RssFeed, RssItem};
