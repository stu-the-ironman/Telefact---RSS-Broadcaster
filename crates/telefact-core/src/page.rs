use crate::color::TeletextColor;
use crate::grid::{blank_row, fill_bg, put_run, Row, GRID_COLS, PAGE_BODY_ROWS};

pub const MIN_PAGE_NUMBER: u16 = 100;
pub const MAX_PAGE_NUMBER: u16 = 899;

/// Teletext page numbers live in the 100-899 range.
pub const fn is_valid_page_number(page: u16) -> bool {
    page >= MIN_PAGE_NUMBER && page <= MAX_PAGE_NUMBER
}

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
    /// pages built from `content`/`panels` (RSS stories) are laid out using
    /// the same rules the legacy renderer used.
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
        ];

        let panels = vec![BoxPanel {
            start_row: 13,
            lines: vec![
                ContentLine::new("Telefact RSS Reader", TeletextColor::Yellow),
                ContentLine::new("Fetches live RSS feeds and", TeletextColor::White),
                ContentLine::new("displays them as Teletext pages.", TeletextColor::Cyan),
            ],
            border_color: TeletextColor::Red,
            fill_color: None,
        }];

        let mut page = Self::new(100, 1, "TELEFACT", "INFO", content);
        page.panels = panels;
        page
    }
}

pub fn wrap_text(text: &str, max_line_length: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current_line = String::new();

    for word in text.split_whitespace() {
        if current_line.is_empty() {
            current_line = word.to_owned();
        } else if current_line.len() + 1 + word.len() <= max_line_length {
            current_line.push(' ');
            current_line.push_str(word);
        } else {
            let padded = format!("{:<width$}", current_line, width = max_line_length);
            lines.push(padded);
            current_line = word.to_owned();
        }
    }

    if !current_line.is_empty() {
        let padded = format!("{:<width$}", current_line, width = max_line_length);
        lines.push(padded);
    }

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
        assert!(!page.panels.is_empty());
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
    fn body_rows_renders_content_and_panel() {
        let page = TeletextPage::default_sample();
        let rows = page.body_rows();
        let row0: String = rows[0].iter().map(|c| c.glyph as char).collect();
        assert!(row0.starts_with("TELEFACT"));
        let panel_title: String = rows[14].iter().map(|c| c.glyph as char).collect();
        assert!(panel_title.contains("Telefact RSS Reader"));
        assert_eq!(rows[13][0].bg, TeletextColor::Red);
        assert_eq!(rows[14][0].bg, TeletextColor::Red);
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
