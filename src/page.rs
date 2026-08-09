#![allow(dead_code)]

use crate::colors::ColorRgb;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeletextColor {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
}

impl TeletextColor {
    pub fn to_rgb(self) -> ColorRgb {
        match self {
            Self::Black => crate::colors::BLACK,
            Self::Red => crate::colors::RED,
            Self::Green => crate::colors::GREEN,
            Self::Yellow => crate::colors::YELLOW,
            Self::Blue => crate::colors::BLUE,
            Self::Magenta => crate::colors::MAGENTA,
            Self::Cyan => crate::colors::CYAN,
            Self::White => crate::colors::WHITE,
        }
    }
}

#[derive(Debug, Clone)]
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

pub const GRID_COLS: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub glyph: u8,
    pub fg: TeletextColor,
    pub bg: TeletextColor,
    pub graphic: bool,
}

impl Cell {
    pub const fn blank() -> Self {
        Self {
            glyph: b' ',
            fg: TeletextColor::White,
            bg: TeletextColor::Black,
            graphic: false,
        }
    }
}

pub type Row = [Cell; GRID_COLS];

pub fn blank_row() -> Row {
    [Cell::blank(); GRID_COLS]
}

/// Place `text` (7-bit ASCII) into a row starting at `start`, in alpha mode.
pub fn put_run(row: &mut Row, start: usize, text: &str, fg: TeletextColor) {
    for (i, byte) in text.bytes().enumerate() {
        let col = start + i;
        if col >= GRID_COLS {
            break;
        }
        row[col] = Cell {
            glyph: byte & 0x7f,
            fg,
            ..Cell::blank()
        };
    }
}

/// 6-bit mosaic block pattern for a G1 graphic character.
///
/// The teletext G1 mosaic set has two ranges:
///   * 0x20-0x3F -> pattern = `code & 0x1F` (5-bit; space 0x20 = 0)
///   * 0x60-0x7F -> pattern = `code & 0x3F` (6-bit, full pattern)
///
/// Bit 0 = top-left, 1 = top-right, 2 = middle-left, 3 = middle-right,
/// 4 = bottom-left, 5 = bottom-right.
pub fn mosaic_pattern(code: u8) -> u8 {
    if code < 0x40 {
        code & 0x1f
    } else {
        code & 0x3f
    }
}

/// Decode a `.tti`-style content line (escape codes) into a 40-cell row.
///
/// Supported escapes (per the "Viewdata escaped" convention):
/// `A`=red `B`=green `C`=yellow `D`=blue `E`=magenta `F`=cyan `G`=white
/// (alpha mode), `S`=yellow `T`=blue `W`=white (mosaic mode), `]` = set the
/// background colour to the current foreground colour.
pub fn parse_tti_line(line: &str) -> Row {
    let mut row = blank_row();
    let mut fg = TeletextColor::White;
    let mut bg = TeletextColor::Black;
    let mut graphic = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut col = 0;

    while i < bytes.len() && col < GRID_COLS {
        let b = bytes[i];
        if b == 0x1b {
            i += 1;
            if i >= bytes.len() {
                break;
            }
            match bytes[i] {
                b'A' => {
                    fg = TeletextColor::Red;
                    graphic = false;
                }
                b'B' => {
                    fg = TeletextColor::Green;
                    graphic = false;
                }
                b'C' => {
                    fg = TeletextColor::Yellow;
                    graphic = false;
                }
                b'D' => {
                    fg = TeletextColor::Blue;
                    graphic = false;
                }
                b'E' => {
                    fg = TeletextColor::Magenta;
                    graphic = false;
                }
                b'F' => {
                    fg = TeletextColor::Cyan;
                    graphic = false;
                }
                b'G' => {
                    fg = TeletextColor::White;
                    graphic = false;
                }
                b'S' => {
                    fg = TeletextColor::Yellow;
                    graphic = true;
                }
                b'T' => {
                    fg = TeletextColor::Blue;
                    graphic = true;
                }
                b'W' => {
                    fg = TeletextColor::White;
                    graphic = true;
                }
                b']' => {
                    bg = fg;
                }
                _ => {}
            }
            i += 1;
        } else {
            row[col] = Cell {
                glyph: b & 0x7f,
                fg,
                bg,
                graphic,
            };
            col += 1;
            i += 1;
        }
    }

    for cell in row.iter_mut().skip(col) {
        *cell = Cell {
            glyph: b' ',
            fg,
            bg,
            graphic,
        };
    }

    row
}

#[derive(Debug, Clone)]
pub struct BoxPanel {
    pub start_row: usize,
    pub lines: Vec<ContentLine>,
    pub border_color: TeletextColor,
    pub fill_color: Option<TeletextColor>,
}

#[derive(Debug, Clone)]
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

    /// Build a page whose body is a fixed 24-row grid (page rows 1-24).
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

    pub fn default_sample() -> Self {
        let content = vec![
            ContentLine::new("TELEFACT", TeletextColor::White),
            ContentLine::new("Welcome to Telefact, a modern", TeletextColor::Cyan),
            ContentLine::new("Teletext emulator built in Rust.", TeletextColor::Cyan),
            ContentLine::new("", TeletextColor::Cyan),
            ContentLine::new("WHAT IS TELETEXT?", TeletextColor::Yellow),
            ContentLine::new("Teletext was a television service", TeletextColor::Cyan),
            ContentLine::new("used in the UK and other countries.", TeletextColor::Cyan),
            ContentLine::new("It allowed text and simple graphics", TeletextColor::Cyan),
            ContentLine::new("to be displayed on screen. Pages were", TeletextColor::Cyan),
            ContentLine::new("accessed by number and contained news,", TeletextColor::Cyan),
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
        assert_eq!(lines[0].len(), 10);
        assert_eq!(lines[0], "Hi        ");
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
        assert_eq!(TeletextColor::White.to_rgb(), crate::colors::WHITE);
        assert_eq!(TeletextColor::Cyan.to_rgb(), crate::colors::CYAN);
        assert_eq!(TeletextColor::Red.to_rgb(), crate::colors::RED);
        assert_eq!(TeletextColor::Yellow.to_rgb(), crate::colors::YELLOW);
    }

    #[test]
    fn blank_row_is_all_spaces() {
        let row = blank_row();
        assert_eq!(row.len(), GRID_COLS);
        for cell in row {
            assert_eq!(cell.glyph, b' ');
            assert_eq!(cell.fg, TeletextColor::White);
            assert_eq!(cell.bg, TeletextColor::Black);
            assert!(!cell.graphic);
        }
    }

    #[test]
    fn mosaic_pattern_values() {
        // 0x20-0x3F range: only low 5 bits (& 0x1f)
        assert_eq!(mosaic_pattern(0x20), 0b000000); // space = no blocks
        assert_eq!(mosaic_pattern(0x21), 0b000001);
        assert_eq!(mosaic_pattern(0x23), 0b000011);
        assert_eq!(mosaic_pattern(0x2c), 0b001100); // comma = middle row
        assert_eq!(mosaic_pattern(0x3c), 0b011100); // < = mid + bottom-left
        assert_eq!(mosaic_pattern(0x3f), 0b011111); // ? = all except bottom-right
        // 0x60-0x7F range: full 6 bits (& 0x3f)
        assert_eq!(mosaic_pattern(0x60), 0b100000); // backtick = bottom-right only
        assert_eq!(mosaic_pattern(0x70), 0b110000); // p = bottom row
        assert_eq!(mosaic_pattern(0x7c), 0b111100); // | = no top, mid+bottom
        assert_eq!(mosaic_pattern(0x7f), 0b111111); // ~ = all blocks
    }

    #[test]
    fn parse_plain_text_line() {
        let row = parse_tti_line("HELLO");
        assert_eq!(row[0].glyph, b'H');
        assert_eq!(row[1].glyph, b'E');
        assert_eq!(row[4].glyph, b'O');
        assert_eq!(row[5].glyph, b' ');
        assert_eq!(row[0].fg, TeletextColor::White);
        assert!(!row[0].graphic);
    }

    #[test]
    fn parse_alpha_colors() {
        let row = parse_tti_line("\x1bARED\x1bBGREEN\x1bCYELLOW");
        assert_eq!(row[0].fg, TeletextColor::Red);
        assert_eq!(row[3].fg, TeletextColor::Green);
        assert_eq!(row[8].fg, TeletextColor::Yellow);
        assert!(!row[0].graphic);
    }

    #[test]
    fn parse_mosaic_modes() {
        let row = parse_tti_line("\x1bW`ppp\x1bT|||");
        assert!(row[0].graphic);
        assert_eq!(row[0].fg, TeletextColor::White);
        assert_eq!(row[0].glyph, b'`');
        assert!(row[5].graphic);
        assert_eq!(row[5].fg, TeletextColor::Blue);
    }

    #[test]
    fn parse_new_background() {
        let row = parse_tti_line("\x1bD\x1b]\x1bCTEXT");
        assert_eq!(row[0].bg, TeletextColor::Blue);
        assert_eq!(row[0].fg, TeletextColor::Yellow);
        assert_eq!(row[0].glyph, b'T');
        assert!(!row[0].graphic);
    }

    #[test]
    fn parse_line_truncates_to_40() {
        let long = "X".repeat(50);
        let row = parse_tti_line(&long);
        assert_eq!(row.len(), GRID_COLS);
        assert_eq!(row[39].glyph, b'X');
    }

    #[test]
    fn parse_pads_with_current_state() {
        let row = parse_tti_line("\x1bD\x1b]\x1bCTelefact: World");
        for cell in row.iter().skip(15) {
            assert_eq!(cell.glyph, b' ');
            assert_eq!(cell.bg, TeletextColor::Blue);
            assert_eq!(cell.fg, TeletextColor::Yellow);
        }
    }

    #[test]
    fn put_run_writes_cells() {
        let mut row = blank_row();
        put_run(&mut row, 4, "ABC", TeletextColor::Cyan);
        assert_eq!(row[4].glyph, b'A');
        assert_eq!(row[4].fg, TeletextColor::Cyan);
        assert_eq!(row[6].glyph, b'C');
        assert_eq!(row[7].glyph, b' ');
    }
}
