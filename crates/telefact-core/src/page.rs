use crate::color::TeletextColor;
use crate::grid::{blank_row, fill_bg, put_run, Row, GRID_COLS, PAGE_BODY_ROWS};

pub const MIN_PAGE_NUMBER: u16 = 100;
pub const MAX_PAGE_NUMBER: u16 = 899;

/// Service title shown in the shared chrome service block.
pub const SERVICE_NAME: &str = "TELEFACT";

/// Teletext page numbers live in the 100-899 range.
pub const fn is_valid_page_number(page: u16) -> bool {
    page >= MIN_PAGE_NUMBER && page <= MAX_PAGE_NUMBER
}

/// A line of page content. `text` holds G0-encoded Teletext cells (see
/// `charset::encode_text`); each ASCII character maps to one 40-column cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentLine {
    pub text: String,
    pub fg: TeletextColor,
}

impl ContentLine {
    pub fn new(text: &str, fg: TeletextColor) -> Self {
        Self {
            text: text.to_owned(),
            fg,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoxPanel {
    pub start_row: usize,
    pub lines: Vec<ContentLine>,
    pub border_color: TeletextColor,
    pub fill_color: Option<TeletextColor>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeletextPage {
    pub page_number: u16,
    pub sub_page: u8,
    pub service_name: String,
    pub section_label: String,
    pub content: Vec<ContentLine>,
    pub panels: Vec<BoxPanel>,
    pub rows: Vec<Row>,
}

impl TeletextPage {
    pub fn new(
        page_number: u16,
        sub_page: u8,
        service_name: &str,
        section_label: &str,
        content: Vec<ContentLine>,
    ) -> Self {
        Self {
            page_number,
            sub_page,
            service_name: service_name.to_owned(),
            section_label: section_label.to_owned(),
            content,
            panels: Vec::new(),
            rows: Vec::new(),
        }
    }

    /// Build a page whose body is a fixed grid of body rows (page rows 1-23).
    pub fn from_rows(
        page_number: u16,
        sub_page: u8,
        service_name: &str,
        section_label: &str,
        rows: Vec<Row>,
    ) -> Self {
        Self {
            page_number,
            sub_page,
            service_name: service_name.to_owned(),
            section_label: section_label.to_owned(),
            content: Vec::new(),
            panels: Vec::new(),
            rows,
        }
    }

    /// Render the page body as exactly 23 rows of 40 cells.
    ///
    /// Pages authored with explicit `rows` (templates) are returned directly;
    /// pages built from `content`/`panels` are laid out using the same rules
    /// the legacy renderer used.
    pub fn body_rows(&self) -> Vec<Row> {
        let mut grid: Vec<Row> = vec![blank_row(); PAGE_BODY_ROWS];

        if !self.rows.is_empty() {
            for (i, row) in self.rows.iter().take(PAGE_BODY_ROWS).enumerate() {
                grid[i] = *row;
            }
            return grid;
        }

        for (i, line) in self.content.iter().take(PAGE_BODY_ROWS).enumerate() {
            let mut row = blank_row();
            put_run(&mut row, 0, &line.text, line.fg);
            grid[i] = row;
        }

        for panel in &self.panels {
            if panel.start_row >= PAGE_BODY_ROWS {
                continue;
            }
            let top = panel.start_row;
            fill_bg(&mut grid[top], 0, GRID_COLS, panel.border_color);

            for (j, line) in panel.lines.iter().enumerate() {
                let r = top + 1 + j;
                if r >= PAGE_BODY_ROWS {
                    break;
                }
                if let Some(fill) = panel.fill_color {
                    fill_bg(&mut grid[r], 0, GRID_COLS, fill);
                }
                grid[r][0].bg = panel.border_color;
                grid[r][GRID_COLS - 1].bg = panel.border_color;
                put_run(&mut grid[r], 1, &line.text, line.fg);
            }

            let bottom = top + 1 + panel.lines.len();
            if bottom < PAGE_BODY_ROWS {
                fill_bg(&mut grid[bottom], 0, GRID_COLS, panel.border_color);
            }
        }

        grid
    }

    pub fn default_sample() -> Self {
        let content = vec![
            ContentLine::new("TELEFACT", TeletextColor::White),
            ContentLine::new("Welcome to Telefact, a modern", TeletextColor::Cyan),
            ContentLine::new("Teletext framework built in Rust.", TeletextColor::Cyan),
            ContentLine::new("", TeletextColor::Cyan),
            ContentLine::new("WHAT IS TELETEXT?", TeletextColor::Yellow),
            ContentLine::new("Teletext was a television service", TeletextColor::Cyan),
            ContentLine::new("used in the UK and other countries.", TeletextColor::Cyan),
            ContentLine::new("It allowed text and simple graphics", TeletextColor::Cyan),
            ContentLine::new("to be displayed on screen. Pages were", TeletextColor::Cyan),
            ContentLine::new(
                "accessed by number and contained news,",
                TeletextColor::Cyan,
            ),
            ContentLine::new("weather, sports results, and more.", TeletextColor::Cyan),
            ContentLine::new("", TeletextColor::White),
            ContentLine::new("Telefact RSS Reader", TeletextColor::Yellow),
            ContentLine::new("Fetches live RSS feeds and", TeletextColor::White),
            ContentLine::new("displays them as Teletext pages.", TeletextColor::Cyan),
        ];

        Self::new(100, 1, "TELEFACT", "INFO", content)
    }
}

/// Wrap text into lines of at most `max_line_length` Teletext cells.
///
/// The measurement is per character (one G0 code == one cell), not per UTF-8
/// byte. Words longer than the line width are split across lines. Every
/// returned line is padded with spaces to `max_line_length` cells. The input
/// is expected to be G0-encoded teletext text (see `charset::encode_text` /
/// `text::sanitize_feed_text`).
pub fn wrap_text(text: &str, max_line_length: usize) -> Vec<String> {
    if max_line_length == 0 {
        return Vec::new();
    }

    fn flush(lines: &mut Vec<String>, current: &mut Vec<char>, width: usize) {
        if current.is_empty() {
            return;
        }
        let mut line: String = current.iter().collect();
        if current.len() < width {
            line.extend(std::iter::repeat_n(' ', width - current.len()));
        }
        lines.push(line);
        current.clear();
    }

    let mut lines = Vec::new();
    let mut current: Vec<char> = Vec::with_capacity(max_line_length);

    for word in text.split_whitespace() {
        let word: Vec<char> = word.chars().collect();
        if !current.is_empty() && current.len() + 1 + word.len() > max_line_length {
            flush(&mut lines, &mut current, max_line_length);
        }

        let mut idx = 0;
        while idx < word.len() {
            if !current.is_empty() {
                current.push(' ');
            }
            let space = max_line_length - current.len();
            let take = space.min(word.len() - idx);
            current.extend_from_slice(&word[idx..idx + take]);
            idx += take;
            if current.len() == max_line_length && idx < word.len() {
                flush(&mut lines, &mut current, max_line_length);
            }
        }
    }

    flush(&mut lines, &mut current, max_line_length);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_text_single_line() {
        let lines = wrap_text("Hello", 38);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0], "Hello                                 ");
    }

    #[test]
    fn wrap_text_exact_width() {
        let text = "a".repeat(38);
        let lines = wrap_text(&text, 38);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].len(), 38);
    }

    #[test]
    fn wrap_text_multi_line() {
        let text = "The quick brown fox jumps over the lazy dog";
        let lines = wrap_text(text, 10);
        assert!(lines.len() > 1);
        for line in &lines {
            assert_eq!(line.len(), 10);
        }
    }

    #[test]
    fn wrap_text_empty() {
        let lines = wrap_text("", 38);
        assert!(lines.is_empty());
    }

    #[test]
    fn wrap_text_pads_lines() {
        let lines = wrap_text("Hi", 10);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0], "Hi        ");
    }

    #[test]
    fn wrap_text_splits_words_longer_than_width() {
        let lines = wrap_text("abcdefghijklmnopqrstuvwxyz", 10);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "abcdefghij");
        assert_eq!(lines[1], "klmnopqrst");
        assert_eq!(lines[2], "uvwxyz    ");
    }

    #[test]
    fn wrap_text_counts_cells_per_character() {
        // G0-encoded text is ASCII, but the wrapper must still be
        // character-based for safety with any presentation text.
        let lines = wrap_text("café au lait", 6);
        assert!(lines.iter().all(|line| line.chars().count() == 6));
        assert_eq!(lines[0], "café  ");
        assert_eq!(lines[1], "au    ");
        assert_eq!(lines[2], "lait  ");
    }

    #[test]
    fn wrap_text_zero_width_is_empty() {
        assert!(wrap_text("anything", 0).is_empty());
    }

    #[test]
    fn page_number_range() {
        assert!(!is_valid_page_number(99));
        assert!(is_valid_page_number(100));
        assert!(is_valid_page_number(899));
        assert!(!is_valid_page_number(900));
    }

    #[test]
    fn default_sample_page() {
        let page = TeletextPage::default_sample();
        assert_eq!(page.page_number, 100);
        assert_eq!(page.sub_page, 1);
        assert_eq!(page.service_name, "TELEFACT");
        assert_eq!(page.section_label, "INFO");
        assert!(!page.content.is_empty());
        assert!(page.panels.is_empty());
        let reader_heading = page
            .content
            .iter()
            .find(|line| line.text == "Telefact RSS Reader")
            .expect("sample mentions the RSS reader");
        assert_eq!(reader_heading.fg, TeletextColor::Yellow);
    }

    #[test]
    fn content_line_colors() {
        let line = ContentLine::new("Test", TeletextColor::Yellow);
        assert_eq!(line.fg, TeletextColor::Yellow);
        assert_eq!(line.text, "Test");
    }

    #[test]
    fn teletext_color_to_rgb() {
        assert_eq!(TeletextColor::White.to_rgb(), super::super::color::WHITE);
        assert_eq!(TeletextColor::Cyan.to_rgb(), super::super::color::CYAN);
        assert_eq!(TeletextColor::Red.to_rgb(), super::super::color::RED);
        assert_eq!(TeletextColor::Yellow.to_rgb(), super::super::color::YELLOW);
    }

    #[test]
    fn body_rows_pads_to_23_rows() {
        let page = TeletextPage::default_sample();
        let rows = page.body_rows();
        assert_eq!(rows.len(), PAGE_BODY_ROWS);
        for row in &rows {
            assert_eq!(row.len(), GRID_COLS);
        }
    }

    #[test]
    fn body_rows_render_clean_sample_text_headers() {
        let page = TeletextPage::default_sample();
        let rows = page.body_rows();
        let row0: String = rows[0].iter().map(|c| c.glyph as char).collect();
        assert!(row0.starts_with("TELEFACT"));
        let heading_row = rows
            .iter()
            .position(|row| {
                let text: String = row.iter().map(|c| c.glyph as char).collect();
                text.contains("Telefact RSS Reader")
            })
            .expect("sample has an RSS reader heading");
        let heading_text: String = rows[heading_row].iter().map(|c| c.glyph as char).collect();
        assert!(heading_text.starts_with("Telefact RSS Reader"));
        assert_eq!(rows[heading_row][0].fg, TeletextColor::Yellow);
        for row in &rows {
            assert!(
                row.iter().all(|cell| cell.bg == TeletextColor::Black),
                "sample headers must not paint box borders"
            );
        }
    }

    #[test]
    fn body_rows_renders_explicit_box_panel() {
        let mut page = TeletextPage::new(
            101,
            1,
            "TELEFACT",
            "TEST",
            vec![ContentLine::new("Intro", TeletextColor::White)],
        );
        page.panels = vec![BoxPanel {
            start_row: 2,
            lines: vec![
                ContentLine::new("Boxed heading", TeletextColor::Yellow),
                ContentLine::new("Boxed body", TeletextColor::White),
            ],
            border_color: TeletextColor::Red,
            fill_color: Some(TeletextColor::Blue),
        }];

        let rows = page.body_rows();
        assert!(rows[2].iter().all(|cell| cell.bg == TeletextColor::Red));
        assert_eq!(rows[3][0].bg, TeletextColor::Red);
        assert_eq!(rows[3][1].bg, TeletextColor::Blue);
        assert_eq!(rows[3][1].fg, TeletextColor::Yellow);
        assert_eq!(rows[3][GRID_COLS - 1].bg, TeletextColor::Red);
        assert!(rows[5].iter().all(|cell| cell.bg == TeletextColor::Red));
    }

    #[test]
    fn body_rows_preserves_explicit_rows() {
        let mut row = blank_row();
        put_run(&mut row, 0, "EXPLICIT", TeletextColor::Yellow);
        let page = TeletextPage::from_rows(100, 1, "TELEFACT", "TEST", vec![row]);
        let rows = page.body_rows();
        assert_eq!(rows.len(), PAGE_BODY_ROWS);
        assert_eq!(rows[0][0].glyph, b'E');
        assert_eq!(rows[0][0].fg, TeletextColor::Yellow);
        assert_eq!(rows[1][0].glyph, b' ');
    }
}
