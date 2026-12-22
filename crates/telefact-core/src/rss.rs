use crate::color::TeletextColor;
use crate::page::{wrap_text, BoxPanel, ContentLine, TeletextPage};
use quick_xml::events::Event;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RssItem {
    pub title: String,
    pub description: String,
    pub link: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RssFeed {
    pub title: String,
    pub items: Vec<RssItem>,
}

pub fn fetch_feed(url: &str) -> Result<RssFeed, String> {
    let body: String = ureq::get(url)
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
                let text = e.unescape().unwrap_or_default().to_string();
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
                        if let Some(item) = current_item.take() {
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

    if feed_title.is_empty() {
        feed_title = "RSS Feed".to_owned();
    }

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
        let page = TeletextPage::new(start_page, 1, &feed.title, "RSS", content);
        pages.push(page);
        return pages;
    }

    for (i, item) in feed.items.iter().take(max_items).enumerate() {
        let page_num = start_page.saturating_add(i as u16);
        let sub = 1u8;

        let mut content: Vec<ContentLine> = Vec::new();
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

        let panels = vec![BoxPanel {
            start_row: 0,
            lines: vec![ContentLine::new(&item.title, TeletextColor::Yellow)],
            border_color: TeletextColor::Red,
            fill_color: None,
        }];

        let mut page = TeletextPage::new(page_num, sub, &feed.title, "RSS", content);
        page.panels = panels;
        pages.push(page);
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
    }
}
