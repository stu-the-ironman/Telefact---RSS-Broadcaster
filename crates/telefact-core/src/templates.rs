use crate::color::TeletextColor;
use crate::grid::{blank_row, parse_tti_line, put_run, Row};
use crate::page::{wrap_text, TeletextPage};

const MASTHEAD: &str = "\x1bA\x1b]\x1bG TELEFACT \x1bD\x1b]\x1bGTHE WORLD AT YOUR FINGERTIPS";
const SEPARATOR: &str = "\x1bD```````````````````````````````````````";
const STRAPLINE: &str = "\x1bD\x1b]\x1bCTelefact: The world at your fingertips";

const HEADLINE_WIDTH: usize = 33;
const FIRST_PAGE_ENTRIES: usize = 16;
const NEXT_PAGE_ENTRIES: usize = 17;

/// One index entry. `headline` and `label` are expected to be G0-encoded
/// Teletext text (as produced by `parse_rss` / `sanitize_feed_text`).
#[derive(Debug, Clone, PartialEq, Eq)]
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

/// Build the page-100 front page.
///
/// The front page is a single headline-driven page: a masthead row, a lead
/// headline with its target page, and concise headline rows each pointing to
/// the page containing the full story. Overflowing sections continue on
/// sub-pages 2, 3, ... Row 0 is the header and row 24 the status bar, both
/// composed by the renderer from `chrome::compose_screen`.
pub fn build_index(sections: &[IndexSection], page_number: u16) -> Vec<TeletextPage> {
    if sections.is_empty() {
        return Vec::new();
    }

    let mut pages: Vec<TeletextPage> = Vec::new();
    let lead = &sections[0];
    let mut rest = &sections[1..];

    let (chunk, tail) = rest.split_at(rest.len().min(FIRST_PAGE_ENTRIES));
    pages.push(build_front_page(Some(lead), chunk, page_number, 1));
    rest = tail;

    while !rest.is_empty() {
        let (chunk, tail) = rest.split_at(rest.len().min(NEXT_PAGE_ENTRIES));
        let sub_page = pages.len() as u8 + 1;
        pages.push(build_front_page(None, chunk, page_number, sub_page));
        rest = tail;
    }

    pages
}

fn build_front_page(
    lead: Option<&IndexSection>,
    list: &[IndexSection],
    page_number: u16,
    sub_page: u8,
) -> TeletextPage {
    let mut rows: Vec<Row> = Vec::with_capacity(23);

    rows.push(parse_tti_line(MASTHEAD));
    rows.push(parse_tti_line(SEPARATOR));

    if let Some(lead) = lead {
        let (line1, line2) = headline_lines(&lead.headline);
        rows.push(parse_tti_line(&format!("\x1bG{}", line1)));
        rows.push(parse_tti_line(&format!(
            "\x1bG{:<width$}\x1bC{:03}",
            line2,
            lead.page,
            width = HEADLINE_WIDTH
        )));
        rows.push(parse_tti_line(SEPARATOR));
    } else {
        rows.push(parse_tti_line("\x1bG MORE HEADLINES"));
        rows.push(parse_tti_line(SEPARATOR));
    }

    for section in list {
        rows.push(concise_row(section));
    }

    while rows.len() < 22 {
        rows.push(blank_row());
    }
    rows.push(parse_tti_line(STRAPLINE));

    let label = lead
        .map(|l| l.label.clone())
        .unwrap_or_else(|| "MORE HEADLINES".to_owned());

    TeletextPage::from_rows(page_number, sub_page, "TELEFACT", &label, rows)
}

fn concise_row(section: &IndexSection) -> Row {
    let mut row = blank_row();
    let headline = upper_truncate(&section.headline, 33);
    put_run(&mut row, 0, &headline, TeletextColor::White);
    put_run(
        &mut row,
        35,
        &format!("{:03}", section.page),
        TeletextColor::Yellow,
    );
    row
}

fn upper_truncate(text: &str, max: usize) -> String {
    text.to_uppercase().chars().take(max).collect()
}

fn headline_lines(headline: &str) -> (String, String) {
    let upper: String = headline.to_uppercase();
    let lines = wrap_text(&upper, HEADLINE_WIDTH);
    let line1 = lines
        .first()
        .cloned()
        .unwrap_or_else(|| " ".repeat(HEADLINE_WIDTH));
    let line2 = lines
        .get(1)
        .cloned()
        .unwrap_or_else(|| " ".repeat(HEADLINE_WIDTH));
    (line1, line2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::GRID_COLS;

    fn sample_sections() -> Vec<IndexSection> {
        vec![
            IndexSection::new(
                "BBC News",
                101,
                "Breast cancer checks missing most women under 50 who are at risk",
            ),
            IndexSection::new("NYT Tech", 201, "Chip makers race to meet AI demand"),
            IndexSection::new(
                "Guardian Tech",
                301,
                "Silicon Valley wakes up to regulation",
            ),
        ]
    }

    #[test]
    fn builds_single_front_page_for_few_sections() {
        let pages = build_index(&sample_sections(), 100);
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].page_number, 100);
        assert_eq!(pages[0].sub_page, 1);
    }

    #[test]
    fn every_front_page_has_23_rows_of_40() {
        for page in build_index(&sample_sections(), 100) {
            assert_eq!(page.rows.len(), 23);
            for row in &page.rows {
                assert_eq!(row.len(), GRID_COLS);
            }
        }
    }

    #[test]
    fn masthead_carries_own_logo() {
        let pages = build_index(&sample_sections(), 100);
        let masthead = &pages[0].rows[0];
        assert_eq!(masthead[1].glyph, b'T');
        assert_eq!(masthead[1].fg, TeletextColor::White);
        assert_eq!(masthead[1].bg, TeletextColor::Red);
        assert!(masthead[10..].iter().all(|c| c.bg == TeletextColor::Blue));
    }

    #[test]
    fn lead_headline_shows_text_and_page() {
        let pages = build_index(&sample_sections(), 100);
        let rows = &pages[0].rows;
        assert_eq!(rows[2][0].glyph, b'B');
        assert_eq!(rows[2][0].fg, TeletextColor::White);
        let page_col = rows[3]
            .iter()
            .position(|c| c.fg == TeletextColor::Yellow && c.glyph.is_ascii_digit());
        assert!(page_col.is_some());
    }

    #[test]
    fn concise_rows_list_all_sections() {
        let pages = build_index(&sample_sections(), 100);
        let rows = &pages[0].rows;
        let all_text: String = rows
            .iter()
            .flat_map(|r| r.iter().map(|c| c.glyph as char))
            .collect();
        assert!(all_text.contains("CHIP MAKERS RACE TO MEET AI DEMAN"));
        assert!(all_text.contains("SILICON VALLEY WAKES UP TO REGULA"));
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
    fn headline_uppercased_and_wrapped() {
        let (line1, line2) =
            headline_lines("Breast cancer checks missing most women under 50 who are at risk");
        assert_eq!(line1, line1.to_uppercase());
        assert_eq!(line2, line2.to_uppercase());
        assert!(line1.len() <= HEADLINE_WIDTH);
        assert!(line2.len() <= HEADLINE_WIDTH);
        assert!(!line2.trim().is_empty());
    }

    #[test]
    fn paginates_when_sections_exceed_first_page() {
        let sections: Vec<IndexSection> = (0..20)
            .map(|i| {
                IndexSection::new(
                    &format!("Feed {i}"),
                    200 + i as u16,
                    &format!("Headline number {i}"),
                )
            })
            .collect();
        let pages = build_index(&sections, 100);
        assert!(pages.len() > 1);
        assert_eq!(pages[0].sub_page, 1);
        assert_eq!(pages[1].sub_page, 2);
        assert_eq!(pages[1].page_number, 100);
    }
}
