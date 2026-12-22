use crate::color::TeletextColor;
use crate::grid::{blank_row, fill_bg, put_run, Row, GRID_COLS, PAGE_BODY_ROWS, SCREEN_ROWS};
use crate::page::TeletextPage;

/// Service-level visual chrome shared by every Telefact renderer.
///
/// Layout (matching the original Teletext screen conventions used by the
/// current app):
///   row 0      header: page number, red service block, page indicator, timestamp
///   rows 1-23  page body
///   row 24     status/prompt row: green service/page blocks, timestamp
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
    let mut rows: Vec<Row> = vec![blank_row(); SCREEN_ROWS];
    rows[0] = build_header_row(page, timestamp);

    let body = page.body_rows();
    for (i, row) in body.into_iter().take(PAGE_BODY_ROWS).enumerate() {
        rows[1 + i] = row;
    }

    rows[SCREEN_ROWS - 1] = build_status_row(page, timestamp);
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

fn build_status_row(page: &TeletextPage, timestamp: &str) -> Row {
    let mut row = blank_row();
    fill_bg(&mut row, 0, 8, TeletextColor::Green);
    put_run(&mut row, 0, "TELEFACT", TeletextColor::Black);

    let indicator = page_indicator(page);
    let indicator_width = indicator.chars().count() + 1;
    fill_bg(&mut row, 10, indicator_width, TeletextColor::Green);
    put_run(&mut row, 10, &indicator, TeletextColor::Black);

    let ts_len = timestamp.chars().count();
    let ts_col = GRID_COLS.saturating_sub(ts_len);
    let ts: String = timestamp.chars().take(GRID_COLS).collect();
    put_run(&mut row, ts_col, &ts, TeletextColor::Yellow);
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
    fn status_row_carries_matching_colours() {
        let screen = compose_screen(&sample_page(), "22 Dec 12:00");
        let footer = screen.row(SCREEN_ROWS - 1).unwrap();
        assert_eq!(footer[0].bg, TeletextColor::Green);
        assert_eq!(footer[0].fg, TeletextColor::Black);
        assert_eq!(footer[0].glyph, b'T');
        let text: String = footer.iter().map(|c| c.glyph as char).collect();
        assert!(text.contains("100"));
        assert!(text.ends_with("22 Dec 12:00"));
        let ts_start = GRID_COLS - "22 Dec 12:00".len();
        assert_eq!(footer[ts_start].fg, TeletextColor::Yellow);
    }

    #[test]
    fn subpage_indicator_shows_ratio() {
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
        assert!(footer_text.contains("100/4"));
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
