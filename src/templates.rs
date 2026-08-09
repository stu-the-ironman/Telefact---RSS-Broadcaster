use crate::page::{
    blank_row, parse_tti_line, put_run, Row, TeletextColor, TeletextPage, GRID_COLS,
};

const BORDER_ROW_1: &str = "\x1bW`ppp`ppp`ppp\x1bT||,,,<,,<,,<,,|,,,|,l<,|||";
const BORDER_ROW_2: &str = "\x1bWj $zj $zj tz\x1bT\x1b]\x1bS~7#j~sj~sj~sh~s~4ouz?\x1bT~";
const BORDER_ROW_3: &str = "\x1bWj %jj %jj 'k\x1bT\x1b]\x1bS~upj~pj~pj~ j~ ~5~5j~\x1bT~";
const BORDER_ROW_4: &str = "\x1bW\"###\"###\"###\x1bT##########################";
const SEPARATOR: &str = "\x1bD```````````````````````````````````````";
const STRAPLINE: &str = "\x1bD\x1b]\x1bCTelefact: The world at your fingertips";
const FASTEXT: &str = "\x1bAHeadlines \x1bBSport \x1bCRegionalTV \x1bFA-Z Index";

const HEADLINE_WIDTH: usize = 33;

pub struct IndexSection {
    pub label: String,
    pub page: u16,
    pub headline: String,
}

impl IndexSection {
    pub fn new(label: &str, page: u16, headline: &str) -> Self {
        Self {
            label: label.to_owned(),
            page,
            headline: headline.to_owned(),
        }
    }
}

/// Build the page-100 style rotating index, one sub-page per section.
///
/// The layout mirrors the NMS Ceefax P100 source exactly: mosaic border
/// (rows 1-4), section title + rotating two-line lead headline with target
/// page (rows 5-7), blue separator (row 8), two-column section index
/// (rows 9-21), strapline on a blue background (row 23) and the fastext bar
/// (row 24). Row 0 is the header, drawn by the app.
pub fn build_index(sections: &[IndexSection], page_number: u16) -> Vec<TeletextPage> {
    sections
        .iter()
        .enumerate()
        .map(|(i, section)| build_sub_page(section, (i + 1) as u8, page_number, sections))
        .collect()
}

fn build_sub_page(
    section: &IndexSection,
    sub_page: u8,
    page_number: u16,
    sections: &[IndexSection],
) -> TeletextPage {
    let mut rows: Vec<Row> = Vec::with_capacity(24);

    rows.push(parse_tti_line(BORDER_ROW_1));
    rows.push(parse_tti_line(BORDER_ROW_2));
    rows.push(parse_tti_line(BORDER_ROW_3));
    rows.push(parse_tti_line(BORDER_ROW_4));

    rows.push(parse_tti_line(&format!("\x1bC{}", truncate_str(&section.label, GRID_COLS - 1))));

    let (line1, line2) = headline_lines(&section.headline);
    rows.push(parse_tti_line(&format!("\x1bG{}", line1)));
    rows.push(parse_tti_line(&format!("\x1bG{:<width$}\x1bC{:03}", line2, section.page, width = HEADLINE_WIDTH)));

    rows.push(parse_tti_line(SEPARATOR));

    for r in 0..12 {
        let pair_start = r * 2;
        let left = sections.get(pair_start);
        let right = sections.get(pair_start + 1);
        if r == 3 {
            rows.push(blank_row());
        }
        rows.push(index_entry_row(left, right));
    }

    rows.push(blank_row());
    rows.push(parse_tti_line(STRAPLINE));
    rows.push(parse_tti_line(FASTEXT));

    TeletextPage::from_rows(
        page_number,
        sub_page,
        "TELEFACT",
        &section.label,
        rows,
    )
}

fn index_entry_row(left: Option<&IndexSection>, right: Option<&IndexSection>) -> Row {
    let mut row = blank_row();
    if let Some(section) = left {
        let label = upper_truncate(&section.label, 14);
        put_run(&mut row, 0, &label, TeletextColor::Yellow);
        put_run(&mut row, 14, &format!("{:03}", section.page), TeletextColor::White);
    }
    if let Some(section) = right {
        let label = upper_truncate(&section.label, 16);
        put_run(&mut row, 17, &label, TeletextColor::Yellow);
        put_run(&mut row, 33, &format!("{:03}", section.page), TeletextColor::White);
    }
    row
}

fn upper_truncate(text: &str, max: usize) -> String {
    let upper: String = text.to_uppercase().chars().take(max).collect();
    upper
}

fn truncate_str(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn headline_lines(headline: &str) -> (String, String) {
    let upper: String = headline.to_uppercase();
    let lines = crate::page::wrap_text(&upper, HEADLINE_WIDTH);
    let line1 = lines.first().cloned().unwrap_or_else(|| " ".repeat(HEADLINE_WIDTH));
    let line2 = lines.get(1).cloned().unwrap_or_else(|| " ".repeat(HEADLINE_WIDTH));
    (line1, line2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_sections() -> Vec<IndexSection> {
        vec![
            IndexSection::new("BBC News", 101, "Breast cancer checks missing most women under 50 who are at risk"),
            IndexSection::new("NYT Tech", 201, "Chip makers race to meet AI demand"),
            IndexSection::new("Guardian Tech", 301, "Silicon Valley wakes up to regulation"),
        ]
    }

    #[test]
    fn builds_one_sub_page_per_section() {
        let pages = build_index(&sample_sections(), 100);
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[0].page_number, 100);
        assert_eq!(pages[0].sub_page, 1);
        assert_eq!(pages[1].sub_page, 2);
        assert_eq!(pages[2].sub_page, 3);
    }

    #[test]
    fn every_sub_page_has_24_rows_of_40() {
        for page in build_index(&sample_sections(), 100) {
            assert_eq!(page.rows.len(), 24);
            for row in &page.rows {
                assert_eq!(row.len(), GRID_COLS);
            }
        }
    }

    #[test]
    fn mosaic_border_rows_are_graphic() {
        let pages = build_index(&sample_sections(), 100);
        let rows = &pages[0].rows;
        assert!(rows[0].iter().any(|c| c.graphic));
        assert!(rows[3].iter().any(|c| c.graphic));
    }

    #[test]
    fn section_title_is_yellow() {
        let pages = build_index(&sample_sections(), 100);
        let row = &pages[0].rows[4];
        assert_eq!(row[0].fg, TeletextColor::Yellow);
    }

    #[test]
    fn headline_rows_show_text_and_page() {
        let pages = build_index(&sample_sections(), 100);
        let rows = &pages[0].rows;
        let row5 = &rows[5];
        let row6 = &rows[6];
        assert_eq!(row5[0].glyph, b'B');
        assert_eq!(row5[0].fg, TeletextColor::White);
        let page_col = row6.iter().position(|c| {
            c.fg == TeletextColor::Yellow
                && c.glyph.is_ascii_digit()
        });
        assert!(page_col.is_some());
    }

    #[test]
    fn strapline_uses_blue_background() {
        let pages = build_index(&sample_sections(), 100);
        let strapline = &pages[0].rows[22];
        assert_eq!(strapline[0].bg, TeletextColor::Blue);
        assert_eq!(strapline[0].fg, TeletextColor::Yellow);
        assert!(strapline.iter().all(|c| c.bg == TeletextColor::Blue));
    }

    #[test]
    fn fastext_bar_is_last_row() {
        let pages = build_index(&sample_sections(), 100);
        let fastext = &pages[0].rows[23];
        assert_eq!(fastext[0].fg, TeletextColor::Red);
        assert_eq!(fastext[0].glyph, b'H');
    }

    #[test]
    fn index_lists_all_sections() {
        let pages = build_index(&sample_sections(), 100);
        let page = &pages[0];
        let all_text: String = page
            .rows
            .iter()
            .flat_map(|r| r.iter().map(|c| c.glyph as char))
            .collect();
        assert!(all_text.contains("BBC NEWS"));
        assert!(all_text.contains("NYT TECH"));
        assert!(all_text.contains("GUARDIAN TECH"));
    }

    #[test]
    fn headline_uppercased_and_wrapped() {
        let (line1, line2) = headline_lines("Breast cancer checks missing most women under 50 who are at risk");
        assert_eq!(line1, line1.to_uppercase());
        assert_eq!(line2, line2.to_uppercase());
        assert!(line1.len() <= HEADLINE_WIDTH);
        assert!(line2.len() <= HEADLINE_WIDTH);
        assert!(!line2.trim().is_empty());
    }
}
