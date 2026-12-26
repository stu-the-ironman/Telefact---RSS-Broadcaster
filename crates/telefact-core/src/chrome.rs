use crate::charset::{encode_text, NationalOption};
use crate::color::TeletextColor;
use crate::grid::{blank_row, fill_bg, put_run, Row, GRID_COLS, PAGE_BODY_ROWS, SCREEN_ROWS};
use crate::page::TeletextPage;

/// Optional row 24 status message.
///
/// The status row is blank by default. It is reserved for transient service
/// information (feed/stream errors, alert notifications, rolling notices and
/// occasional ownership lines such as Telefact/Skyfeed service notices); it is
/// not a permanent green service/page bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusLine {
    pub text: String,
    pub color: TeletextColor,
}

impl StatusLine {
    pub fn new(text: impl Into<String>, color: TeletextColor) -> Self {
        Self {
            text: text.into(),
            color,
        }
    }

    pub fn notice(text: impl Into<String>) -> Self {
        Self::new(text, TeletextColor::Cyan)
    }

    pub fn alert(text: impl Into<String>) -> Self {
        Self::new(text, TeletextColor::Yellow)
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self::new(text, TeletextColor::Red)
    }
}

/// Service-level visual chrome shared by every Telefact renderer.
///
/// Layout (following mid-90s Ceefax screen conventions):
///   row 0      header: page number, red service block (`Telefact`), page
///              indicator, timestamp
///   rows 1-23  page body
///   row 24     status row: blank by default; shows an optional transient
///              status message (no timestamp, no permanent service/page bar)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    rows: Vec<Row>,
}

impl Screen {
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn row(&self, index: usize) -> Option<&Row> {
        self.rows.get(index)
    }

    pub fn text_lines(&self) -> Vec<String> {
        self.rows
            .iter()
            .map(|row| row.iter().map(|cell| cell.glyph as char).collect())
            .collect()
    }
}

pub fn compose_screen(page: &TeletextPage, timestamp: &str) -> Screen {
    compose_screen_with_status(page, timestamp, None)
}

pub fn compose_screen_with_status(
    page: &TeletextPage,
    timestamp: &str,
    status: Option<&StatusLine>,
) -> Screen {
    let mut rows: Vec<Row> = vec![blank_row(); SCREEN_ROWS];
    rows[0] = build_header_row(page, timestamp);

    let body = page.body_rows();
    for (i, row) in body.into_iter().take(PAGE_BODY_ROWS).enumerate() {
        rows[1 + i] = row;
    }

    if let Some(status) = status {
        rows[SCREEN_ROWS - 1] = build_status_row(status);
    }
    Screen { rows }
}

fn page_indicator(page: &TeletextPage) -> String {
    if page.sub_page > 1 {
        format!("{:03}/{}", page.page_number, page.sub_page)
    } else {
        format!("{:03}", page.page_number)
    }
}

fn service_text(service_name: &str) -> String {
    let trimmed = service_name.trim();
    if trimmed.eq_ignore_ascii_case("TELEFACT") {
        " Telefact ".to_owned()
    } else {
        let chars: Vec<char> = trimmed.chars().take(8).collect();
        let text: String = chars.into_iter().collect();
        format!(" {text:<8} ")
    }
}

fn build_header_row(page: &TeletextPage, timestamp: &str) -> Row {
    let mut row = blank_row();
    let page_str = format!("  P{:03}", page.page_number);
    put_run(&mut row, 0, &page_str, TeletextColor::White);

    let service = service_text(&page.service_name);
    fill_bg(&mut row, 7, 10, TeletextColor::Red);
    put_run(&mut row, 7, &service, TeletextColor::Yellow);

    let indicator = page_indicator(page);
    put_run(&mut row, 20, &indicator, TeletextColor::White);

    let ts: String = timestamp.chars().take(GRID_COLS - 26).collect();
    put_run(&mut row, 26, &ts, TeletextColor::Yellow);
    row
}

fn build_status_row(status: &StatusLine) -> Row {
    let mut row = blank_row();
    let text = encode_text(status.text.trim(), NationalOption::English);
    if !text.is_empty() {
        put_run(&mut row, 0, &text, status.color);
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::TeletextPage;

    fn sample_page() -> TeletextPage {
        TeletextPage::default_sample()
    }

    #[test]
    fn screen_has_25_rows_of_40_cells() {
        let screen = compose_screen(&sample_page(), "22 Dec 12:00");
        assert_eq!(screen.rows().len(), SCREEN_ROWS);
        for row in screen.rows() {
            assert_eq!(row.len(), GRID_COLS);
        }
    }

    #[test]
    fn header_matches_teletext_layout() {
        let screen = compose_screen(&sample_page(), "22 Dec 12:00");
        let header = screen.row(0).unwrap();
        let text: String = header.iter().map(|c| c.glyph as char).collect();
        assert!(text.starts_with("  P100"));
        assert_eq!(header[7].bg, TeletextColor::Red);
        assert_eq!(header[8].glyph, b'T');
        assert_eq!(header[8].fg, TeletextColor::Yellow);
        assert!(text.contains("22 Dec 12:00"));
    }

    #[test]
    fn status_row_is_blank_by_default_without_timestamp() {
        let timestamp = "22 Dec 12:00";
        let screen = compose_screen(&sample_page(), timestamp);
        let footer = screen.row(SCREEN_ROWS - 1).unwrap();
        assert!(footer
            .iter()
            .all(|cell| cell.glyph == b' ' && cell.bg == TeletextColor::Black));
        let text: String = footer.iter().map(|c| c.glyph as char).collect();
        assert!(!text.contains(timestamp));
    }

    #[test]
    fn status_row_only_renders_when_a_status_is_supplied() {
        let status = StatusLine::error("Feed update failed");
        let screen = compose_screen_with_status(&sample_page(), "22 Dec 12:00", Some(&status));
        let footer = screen.row(SCREEN_ROWS - 1).unwrap();
        let text: String = footer.iter().map(|c| c.glyph as char).collect();
        assert!(text.starts_with("Feed update failed"));
        assert_eq!(footer[0].fg, TeletextColor::Red);
        assert_eq!(footer[0].bg, TeletextColor::Black);
        assert!(footer["Feed update failed".len()..]
            .iter()
            .all(|cell| cell.glyph == b' ' && cell.bg == TeletextColor::Black));
    }

    #[test]
    fn subpage_indicator_shows_ratio_in_header_only() {
        let mut page = sample_page();
        page.sub_page = 4;
        let screen = compose_screen(&page, "");
        let header_text: String = screen
            .row(0)
            .unwrap()
            .iter()
            .map(|c| c.glyph as char)
            .collect();
        assert!(header_text.contains("100/4"));
        let footer_text: String = screen
            .row(SCREEN_ROWS - 1)
            .unwrap()
            .iter()
            .map(|c| c.glyph as char)
            .collect();
        assert_eq!(footer_text.trim(), "");
    }

    #[test]
    fn body_rows_land_between_header_and_footer() {
        let page = TeletextPage::default_sample();
        let screen = compose_screen(&page, "");
        let body = page.body_rows();
        assert_eq!(screen.row(1).unwrap(), &body[0]);
        assert_eq!(
            screen.row(PAGE_BODY_ROWS).unwrap(),
            &body[PAGE_BODY_ROWS - 1]
        );
    }
}
