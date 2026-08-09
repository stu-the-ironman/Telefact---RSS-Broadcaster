use crate::page::TeletextPage;
use crate::rss;

const COLS: usize = 40;
const ROWS: usize = 24;

pub fn run_headless(rss_urls: &[String], page_start: u16, cycle_ms: u64) {
    println!("[Headless] Starting Teletext headless mode");
    println!("[Headless] Feeds: {}, page start: {}, cycle: {}ms", rss_urls.len(), page_start, cycle_ms);

    let mut all_pages: Vec<TeletextPage> = Vec::new();

    for (i, url) in rss_urls.iter().enumerate() {
        let start = page_start + (i as u16 * 100);
        match rss::fetch_feed(url) {
            Ok(feed) => {
                let count = feed.items.len();
                let pages = rss::feed_to_pages(&feed, start);
                all_pages.extend(pages);
                println!("[Headless] Fetched {}: {} items", feed.title, count);
            }
            Err(e) => {
                eprintln!("[Headless] Failed to fetch {}: {e}", url);
            }
        }
    }

    if all_pages.is_empty() {
        println!("[Headless] No pages loaded, creating default page");
        all_pages.push(TeletextPage::default_sample());
    }

    println!("[Headless] {} pages loaded, cycling...", all_pages.len());
    println!();

    let mut index = 0;
    loop {
        let page = &all_pages[index];
        render_page_text(page);

        index = (index + 1) % all_pages.len();
        std::thread::sleep(std::time::Duration::from_millis(cycle_ms));
    }
}

fn render_page_text(page: &TeletextPage) {
    let header = format!(
        "P{:03}/{:02}  {}  {}",
        page.page_number,
        page.sub_page,
        page.service_name,
        page.section_label
    );

    println!("+{}+", "-".repeat(COLS - 2));
    println!("|{:<width$}|", header, width = COLS - 2);

    let mut grid: Vec<Vec<char>> = vec![vec![' '; COLS]; ROWS];

    for (i, line) in page.content.iter().enumerate() {
        if i >= ROWS - 2 {
            break;
        }
        let row = i + 1;
        for (j, ch) in line.text.chars().enumerate() {
            if j < COLS {
                grid[row][j] = ch;
            }
        }
    }

    for panel in &page.panels {
        let start = panel.start_row + 1;
        if start < ROWS {
            let border_char = '+';
            let border_row = format!(
                "{}{}{}",
                border_char,
                "-".repeat(COLS - 2),
                border_char
            );
            if start > 0 && start - 1 < ROWS {
                let chars: Vec<char> = border_row.chars().collect();
                for (j, &ch) in chars.iter().enumerate().take(COLS) {
                    grid[start - 1][j] = ch;
                }
            }
        }
    }

    for (i, row) in grid.iter().enumerate() {
        if i == 0 {
            continue;
        }
        let line: String = row.iter().collect();
        println!("|{}|", line);
    }

    let footer = format!("p{:03}              \u{2190} \u{2192} Cycle", page.page_number);
    println!("|{:<width$}|", footer, width = COLS - 2);
    println!("+{}+", "-".repeat(COLS - 2));
    println!();
}
