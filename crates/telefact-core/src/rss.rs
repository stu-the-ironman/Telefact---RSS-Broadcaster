use crate::charset::NationalOption;
use crate::color::TeletextColor;
use crate::page::{wrap_text, ContentLine, TeletextPage, SERVICE_NAME};
use crate::text::sanitize_feed_text;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Default end-to-end timeout for one HTTP feed request (connect, headers and
/// body) so a stalled server cannot block the refresh worker or shutdown.
pub const FEED_FETCH_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RssItem {
    pub title: String,
    pub description: String,
    pub link: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RssFeed {
    pub title: String,
    pub items: Vec<RssItem>,
}

pub fn fetch_feed(url: &str) -> Result<RssFeed, String> {
    fetch_feed_with_timeout(url, FEED_FETCH_TIMEOUT)
}

/// Fetch and parse an RSS feed with an explicit end-to-end timeout.
pub fn fetch_feed_with_timeout(url: &str, timeout: Duration) -> Result<RssFeed, String> {
    let body: String = ureq::get(url)
        .config()
        .timeout_global(Some(timeout))
        .build()
        .header("User-Agent", "Telefact/0.3")
        .call()
        .map_err(|e| format!("HTTP request failed: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Failed to read response body: {e}"))?;

    parse_rss(&body)
}

pub fn parse_rss(xml: &str) -> Result<RssFeed, String> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();

    let mut feed_title = String::new();
    let mut items: Vec<RssItem> = Vec::new();
    let mut current_item: Option<RssItem> = None;
    let mut in_title = false;
    let mut in_description = false;
    let mut in_item = false;
    let mut in_channel = false;
    let mut in_link = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_lowercase();
                match tag.as_str() {
                    "channel" => in_channel = true,
                    "item" if in_channel => {
                        in_item = true;
                        current_item = Some(RssItem {
                            title: String::new(),
                            description: String::new(),
                            link: String::new(),
                        });
                    }
                    "title" => {
                        if in_item || (in_channel && feed_title.is_empty()) {
                            in_title = true;
                        }
                    }
                    "description" if in_item => in_description = true,
                    "link" if in_item => in_link = true,
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                // Keep raw text; entity decoding happens in `sanitize_feed_text`
                // so XML/HTML entities in both escaped and CDATA text are handled
                // uniformly and unknown HTML entities are not dropped.
                let text = String::from_utf8_lossy(e.as_ref());
                if in_title {
                    if in_item {
                        if let Some(ref mut item) = current_item {
                            item.title.push_str(&text);
                        }
                    } else if in_channel {
                        feed_title.push_str(&text);
                    }
                }
                if in_description {
                    if let Some(ref mut item) = current_item {
                        item.description.push_str(&text);
                    }
                }
                if in_link {
                    if let Some(ref mut item) = current_item {
                        item.link.push_str(&text);
                    }
                }
            }
            Ok(Event::CData(e)) => {
                let text = String::from_utf8_lossy(e.as_ref());
                if in_title {
                    if in_item {
                        if let Some(ref mut item) = current_item {
                            item.title.push_str(&text);
                        }
                    } else if in_channel {
                        feed_title.push_str(&text);
                    }
                }
                if in_description {
                    if let Some(ref mut item) = current_item {
                        item.description.push_str(&text);
                    }
                }
                if in_link {
                    if let Some(ref mut item) = current_item {
                        item.link.push_str(&text);
                    }
                }
            }
            Ok(Event::End(e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_lowercase();
                match tag.as_str() {
                    "channel" => in_channel = false,
                    "item" => {
                        if let Some(mut item) = current_item.take() {
                            item.title = sanitize_feed_text(&item.title, NationalOption::English);
                            item.description =
                                sanitize_feed_text(&item.description, NationalOption::English);
                            item.link = sanitize_feed_text(&item.link, NationalOption::English);
                            items.push(item);
                        }
                        in_item = false;
                    }
                    "title" => in_title = false,
                    "description" => in_description = false,
                    "link" => in_link = false,
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(format!(
                    "XML parse error at position {}: {e}",
                    reader.buffer_position()
                ))
            }
            _ => {}
        }
        buf.clear();
    }

    let feed_title = sanitize_feed_text(&feed_title, NationalOption::English);
    let feed_title = if feed_title.is_empty() {
        "RSS Feed".to_owned()
    } else {
        feed_title
    };

    Ok(RssFeed {
        title: feed_title,
        items,
    })
}

pub fn feed_to_pages(feed: &RssFeed, start_page: u16) -> Vec<TeletextPage> {
    feed_to_pages_limited(feed, start_page, usize::MAX)
}

/// Convert a feed into Teletext pages starting at `start_page`, capped at
/// `max_items` story pages.
pub fn feed_to_pages_limited(
    feed: &RssFeed,
    start_page: u16,
    max_items: usize,
) -> Vec<TeletextPage> {
    let max_line_len = 38;
    let mut pages: Vec<TeletextPage> = Vec::new();

    if feed.items.is_empty() || max_items == 0 {
        let content = vec![ContentLine::new("No items in feed", TeletextColor::Yellow)];
        let page = TeletextPage::new(start_page, 1, SERVICE_NAME, "RSS", content);
        pages.push(page);
        return pages;
    }

    for (i, item) in feed.items.iter().take(max_items).enumerate() {
        let page_num = start_page.saturating_add(i as u16);
        let sub = 1u8;

        // Mid-90s Ceefax story pages lead with a clean text headline on black
        // rather than a framed box: wrapped yellow title rows, one blank
        // separator row, then the cyan description (and optional white link).
        let title_lines = wrap_text(&item.title, max_line_len);
        let mut content: Vec<ContentLine> = Vec::new();
        for line in &title_lines {
            content.push(ContentLine::new(line, TeletextColor::Yellow));
        }
        content.push(ContentLine::new("", TeletextColor::White));

        let desc_lines = wrap_text(&item.description, max_line_len);
        for line in &desc_lines {
            content.push(ContentLine::new(line, TeletextColor::Cyan));
        }

        if !item.link.is_empty() {
            let link_label = format!("Link: {}", item.link);
            let link_lines = wrap_text(&link_label, max_line_len);
            content.push(ContentLine::new("", TeletextColor::White));
            for line in &link_lines {
                content.push(ContentLine::new(line, TeletextColor::White));
            }
        }

        pages.push(TeletextPage::new(
            page_num,
            sub,
            SERVICE_NAME,
            "RSS",
            content,
        ));
    }

    pages
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0">
  <channel>
    <title>Test Feed</title>
    <item>
      <title>First Article</title>
      <description>This is the first article description that is a bit longer to test wrapping.</description>
      <link>https://example.com/1</link>
    </item>
    <item>
      <title>Second Article</title>
      <description>Short desc.</description>
      <link>https://example.com/2</link>
    </item>
  </channel>
</rss>"#;

    #[test]
    fn parse_valid_rss() {
        let feed = parse_rss(SAMPLE_XML).unwrap();
        assert_eq!(feed.title, "Test Feed");
        assert_eq!(feed.items.len(), 2);
        assert_eq!(feed.items[0].title, "First Article");
        assert_eq!(feed.items[0].link, "https://example.com/1");
        assert_eq!(feed.items[1].title, "Second Article");
    }

    #[test]
    fn parse_empty_feed() {
        let xml = r#"<?xml version="1.0"?>
<rss version="2.0">
  <channel>
    <title>Empty</title>
  </channel>
</rss>"#;
        let feed = parse_rss(xml).unwrap();
        assert_eq!(feed.title, "Empty");
        assert!(feed.items.is_empty());
    }

    #[test]
    fn feed_to_pages_creates_pages() {
        let feed = RssFeed {
            title: "Test".to_owned(),
            items: vec![
                RssItem {
                    title: "A".to_owned(),
                    description: "Desc A".to_owned(),
                    link: String::new(),
                },
                RssItem {
                    title: "B".to_owned(),
                    description: "Desc B".to_owned(),
                    link: String::new(),
                },
            ],
        };
        let pages = feed_to_pages(&feed, 200);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].page_number, 200);
        assert_eq!(pages[1].page_number, 201);
        // Story pages always carry the Telefact service title, never the RSS
        // feed's channel title (which would otherwise truncate in the header).
        assert!(pages.iter().all(|page| page.service_name == SERVICE_NAME));
    }

    #[test]
    fn feed_to_pages_respects_item_limit() {
        let feed = parse_rss(SAMPLE_XML).unwrap();
        let pages = feed_to_pages_limited(&feed, 200, 1);
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].page_number, 200);
    }

    #[test]
    fn feed_to_pages_empty_items() {
        let feed = RssFeed {
            title: "Empty".to_owned(),
            items: vec![],
        };
        let pages = feed_to_pages(&feed, 300);
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].page_number, 300);
        assert_eq!(pages[0].service_name, SERVICE_NAME);
    }

    #[test]
    fn parse_sanitizes_cdata_markup_and_entities() {
        let xml = r#"<?xml version="1.0"?>
<rss version="2.0">
  <channel>
    <title><![CDATA[News &amp; Sport]]></title>
    <item>
      <title>It&#8217;s &pound;5 &#8212; <![CDATA[<b>Big</b> news]]></title>
      <description><![CDATA[<p>First &nbsp; line</p><p>Second &amp; third</p>]]></description>
      <link>https://example.com/a?x=1&amp;y=2</link>
    </item>
  </channel>
</rss>"#;
        let feed = parse_rss(xml).unwrap();
        assert!(feed.title.is_ascii());
        assert!(feed.title.contains("News & Sport"));
        let item = &feed.items[0];
        assert!(item.title.is_ascii());
        assert!(item.title.contains("It's"));
        assert!(item.title.bytes().any(|b| b == 0x23), "pound code");
        assert!(item.title.contains("Big news"));
        assert!(!item.title.contains('<'));
        assert!(item.description.contains("First line"));
        assert!(item.description.contains("Second & third"));
        assert_eq!(item.link, "https://example.com/a?x=1&y=2");
    }

    #[test]
    fn parse_handles_unknown_named_entities_without_dropping_text() {
        let xml = r#"<rss version="2.0"><channel><title>T</title><item>
            <title>Fish &amp; Chips &nbsp; today</title>
            <description>&lt;p&gt;Hello&lt;/p&gt;</description>
        </item></channel></rss>"#;
        let feed = parse_rss(xml).unwrap();
        assert!(feed.items[0].title.contains("Fish & Chips"));
        assert!(feed.items[0].title.contains("today"));
        assert_eq!(feed.items[0].description, "Hello");
    }

    #[test]
    fn feed_pages_render_sanitised_titles_and_descriptions() {
        let xml = r#"<rss version="2.0"><channel><title>Feed</title><item>
            <title>Headline</title>
            <description><![CDATA[<p>Body</p>]]></description>
        </item></channel></rss>"#;
        let feed = parse_rss(xml).unwrap();
        let pages = feed_to_pages(&feed, 200);
        assert!(pages[0].panels.is_empty());
        let rows = pages[0].body_rows();

        let title: String = rows[0].iter().map(|cell| cell.glyph as char).collect();
        assert!(title.starts_with("Headline"));
        assert_eq!(rows[0][0].fg, TeletextColor::Yellow);
        assert!(rows[1].iter().all(|cell| cell.glyph == b' '));

        let body: String = rows[2].iter().map(|cell| cell.glyph as char).collect();
        assert!(body.starts_with("Body"));
        assert_eq!(rows[2][0].fg, TeletextColor::Cyan);
        assert!(rows
            .iter()
            .all(|row| row.iter().all(|cell| cell.bg == TeletextColor::Black)));
    }

    #[test]
    fn feed_pages_wrap_long_titles_without_box_borders() {
        let long_title = "Telefact wraps long headlines across rows instead of cutting them off";
        let feed = RssFeed {
            title: "Feed".to_owned(),
            items: vec![RssItem {
                title: long_title.to_owned(),
                description: "Body text".to_owned(),
                link: String::new(),
            }],
        };
        let pages = feed_to_pages(&feed, 200);
        let rows = pages[0].body_rows();
        let title_lines = wrap_text(long_title, 38);
        assert_eq!(title_lines.len(), 2);

        for (i, expected) in title_lines.iter().enumerate() {
            let row_text: String = rows[i].iter().map(|cell| cell.glyph as char).collect();
            assert_eq!(&row_text[..38], expected.as_str());
            assert!(rows[i][..38]
                .iter()
                .all(|cell| cell.fg == TeletextColor::Yellow));
        }

        let separator = title_lines.len();
        assert!(rows[separator].iter().all(|cell| cell.glyph == b' '));

        let desc_row = separator + 1;
        let desc_text: String = rows[desc_row]
            .iter()
            .map(|cell| cell.glyph as char)
            .collect();
        assert!(desc_text.starts_with("Body text"));
        assert!(rows[desc_row][..9]
            .iter()
            .all(|cell| cell.fg == TeletextColor::Cyan));
        assert!(rows
            .iter()
            .all(|row| row.iter().all(|cell| cell.bg == TeletextColor::Black)));
    }

    #[test]
    fn fetch_feed_times_out_when_server_never_responds() {
        use std::io::Read;
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        use std::thread;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let server_stop = stop.clone();
        let server = thread::spawn(move || {
            let mut held = Vec::new();
            loop {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let mut buf = [0u8; 512];
                        let _ = stream.read(&mut buf);
                        held.push(stream);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        if server_stop.load(Ordering::Relaxed) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let err = fetch_feed_with_timeout(
            &format!("http://{addr}/feed.xml"),
            Duration::from_millis(150),
        )
        .unwrap_err();
        assert!(err.contains("HTTP request failed"), "{err}");
        stop.store(true, Ordering::Relaxed);
        server.join().unwrap();
    }
}
