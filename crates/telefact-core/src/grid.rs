use crate::color::TeletextColor;

/// Teletext page width in characters.
pub const GRID_COLS: usize = 40;
/// Content rows below the page header row (page rows 1-23).
pub const PAGE_BODY_ROWS: usize = 23;
/// Full display height: header row + 23 body rows + trailing status/prompt row.
pub const SCREEN_ROWS: usize = 1 + PAGE_BODY_ROWS + 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub glyph: u8,
    pub fg: TeletextColor,
    pub bg: TeletextColor,
    pub graphic: bool,
    pub double_height: bool,
    pub flash: bool,
    pub conceal: bool,
    pub separated: bool,
    pub boxed: bool,
}

impl Cell {
    pub const fn blank() -> Self {
        Self {
            glyph: b' ',
            fg: TeletextColor::White,
            bg: TeletextColor::Black,
            graphic: false,
            double_height: false,
            flash: false,
            conceal: false,
            separated: false,
            boxed: false,
        }
    }
}

pub type Row = [Cell; GRID_COLS];

pub fn blank_row() -> Row {
    [Cell::blank(); GRID_COLS]
}

/// Place `text` into a row starting at `start`, preserving each target cell's
/// background colour.
///
/// `text` is expected to be G0-encoded Teletext text (one char per cell, codes
/// `0x20-0x7F`). Prepare Unicode input with `charset::encode_text` or
/// `text::sanitize_feed_text` first; this function writes raw G0 codes and
/// does not re-encode.
pub fn put_run(row: &mut Row, start: usize, text: &str, fg: TeletextColor) {
    for (i, byte) in text.bytes().enumerate() {
        let col = start + i;
        if col >= GRID_COLS {
            break;
        }
        let bg = row[col].bg;
        row[col] = Cell {
            glyph: byte & 0x7f,
            fg,
            bg,
            ..Cell::blank()
        };
    }
}

/// Fill a run of cells with a background colour, blanking any glyphs.
pub fn fill_bg(row: &mut Row, start: usize, len: usize, bg: TeletextColor) {
    for cell in row.iter_mut().skip(start).take(len) {
        cell.glyph = b' ';
        cell.bg = bg;
        cell.fg = TeletextColor::White;
        cell.graphic = false;
        cell.double_height = false;
        cell.flash = false;
        cell.conceal = false;
        cell.separated = false;
        cell.boxed = false;
    }
}

/// 6-bit mosaic block pattern for a G1 graphic character.
///
/// ETSI EN 300 706 V1.2.1 §12.2 (mosaic colour codes) and §15.7.1 (table 47):
/// for characters in columns 2, 3, 6 and 7 of the G1 set, code bits 1-5 and 7
/// select the top-left, top-right, middle-left, middle-right, lower-left and
/// lower-right blocks respectively. Codes 0x40-0x5F are G0 alphanumerics, not
/// mosaics.
///
/// Returned bit layout: bit 0 = top-left, 1 = top-right, 2 = middle-left,
/// 3 = middle-right, 4 = bottom-left, 5 = bottom-right.
pub fn mosaic_pattern(code: u8) -> u8 {
    if code < 0x40 {
        code & 0x1f
    } else {
        code & 0x3f
    }
}

/// `true` when `code` addresses a G1 block mosaic character. The G1 set spans
/// 0x20-0x7F, but 0x40-0x5F carry G0 alphanumerics (ETSI EN 300 706 table 47,
/// note 1).
fn is_mosaic_code(code: u8) -> bool {
    matches!(code, 0x20..=0x3f | 0x60..=0x7f)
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
                ..Cell::blank()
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
            ..Cell::blank()
        };
    }

    row
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextMode {
    Alpha,
    Mosaic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HeldMosaic {
    glyph: u8,
    separated: bool,
}

/// Level 1 display attributes at a point in a row.
///
/// Start-of-row defaults per ETSI EN 300 706 V1.2.1 §12.2, table 26:
/// Alpha White (0/7), steady (0/9), end box (0/A), normal size (0/C),
/// contiguous mosaic graphics (1/9), black background (1/C) and released
/// mosaics (1/F), with conceal off.
#[derive(Debug, Clone, Copy)]
struct SpecAttributes {
    fg: TeletextColor,
    bg: TeletextColor,
    mode: TextMode,
    double_height: bool,
    flash: bool,
    conceal: bool,
    separated: bool,
    boxed: bool,
    hold_mosaic: bool,
    held_mosaic: Option<HeldMosaic>,
}

impl Default for SpecAttributes {
    fn default() -> Self {
        Self {
            fg: TeletextColor::White,
            bg: TeletextColor::Black,
            mode: TextMode::Alpha,
            double_height: false,
            flash: false,
            conceal: false,
            separated: false,
            boxed: false,
            hold_mosaic: false,
            held_mosaic: None,
        }
    }
}

impl SpecAttributes {
    fn cell(&self, glyph: u8, graphic: bool) -> Cell {
        Cell {
            glyph,
            fg: self.fg,
            bg: self.bg,
            graphic,
            double_height: self.double_height,
            flash: self.flash,
            conceal: self.conceal,
            separated: self.separated,
            boxed: self.boxed,
        }
    }

    /// Cell displayed for a spacing attribute: normally a SPACE with the
    /// attributes in force at that cell. Under Hold Mosaics, the held G1
    /// character replaces the SPACE (keeping its original contiguous or
    /// separated form).
    fn attribute_cell(&self) -> Cell {
        if self.mode == TextMode::Mosaic && self.hold_mosaic {
            if let Some(held) = self.held_mosaic {
                return Cell {
                    glyph: held.glyph,
                    fg: self.fg,
                    bg: self.bg,
                    graphic: true,
                    double_height: self.double_height,
                    flash: self.flash,
                    conceal: self.conceal,
                    separated: held.separated,
                    boxed: self.boxed,
                };
            }
        }
        self.cell(b' ', false)
    }
}

/// Apply a spacing attribute code (0x00-0x1F) to `attr`.
///
/// Returns `true` when the code is "Set-After" (the attribute takes effect at
/// the following character space), `false` for "Set-At" (the attribute
/// applies immediately, including the attribute's own cell). Timing and
/// semantics follow ETSI EN 300 706 V1.2.1 §12.2, table 26.
fn apply_control(attr: &mut SpecAttributes, code: u8) -> bool {
    match code {
        0x00..=0x07 => {
            if attr.mode != TextMode::Alpha {
                attr.mode = TextMode::Alpha;
                attr.held_mosaic = None;
            }
            attr.fg = TeletextColor::from_palette_index(code as usize);
            attr.conceal = false;
            true
        }
        0x08 => {
            attr.flash = true;
            true
        }
        0x09 => {
            attr.flash = false;
            false
        }
        0x0a => {
            attr.boxed = false;
            true
        }
        0x0b => {
            attr.boxed = true;
            true
        }
        0x0c => {
            if attr.double_height {
                attr.double_height = false;
                attr.held_mosaic = None;
            }
            false
        }
        0x0d => {
            if !attr.double_height {
                attr.double_height = true;
                attr.held_mosaic = None;
            }
            true
        }
        // 0x0E Double Width and 0x0F Double Size have no response at Level 1
        // (they still occupy a character cell).
        0x0e | 0x0f => true,
        0x10..=0x17 => {
            if attr.mode != TextMode::Mosaic {
                attr.mode = TextMode::Mosaic;
                attr.held_mosaic = None;
            }
            attr.fg = TeletextColor::from_palette_index((code - 0x10) as usize);
            attr.conceal = false;
            true
        }
        0x18 => {
            attr.conceal = true;
            false
        }
        0x19 => {
            attr.separated = false;
            false
        }
        0x1a => {
            attr.separated = true;
            false
        }
        // 0x1B ESC toggles G0 sets (national option support is a later slice).
        0x1b => true,
        0x1c => {
            attr.bg = TeletextColor::Black;
            false
        }
        0x1d => {
            attr.bg = attr.fg;
            false
        }
        0x1e => {
            attr.hold_mosaic = true;
            false
        }
        0x1f => {
            // Releasing mosaics does not clear the held-mosaic character.
            attr.hold_mosaic = false;
            true
        }
        _ => true,
    }
}

/// Decode a raw World System Teletext Level 1 row.
///
/// Control codes 0x00-0x1F are spacing attributes per ETSI EN 300 706
/// V1.2.1 §12.2: each occupies one cell (displayed as a SPACE, or as the
/// held mosaic under Hold Mosaics) and changes the attribute state for
/// following characters. Set-At attributes apply at their own cell,
/// Set-After attributes at the following cell. Unsupported control codes
/// still occupy their cell.
///
/// Double Height is stored per cell (`Cell::double_height`); per §12.2 code
/// 0/D the affected characters stretch into the following display row, which
/// the renderer resolves.
pub fn parse_wst_line(bytes: &[u8]) -> Row {
    let mut row = blank_row();
    let mut attr = SpecAttributes::default();
    let mut col = 0;

    for &raw in bytes {
        if col >= GRID_COLS {
            break;
        }
        let b = raw & 0x7f;
        if b < 0x20 {
            let previous = attr;
            let set_after = apply_control(&mut attr, b);
            let effective = if set_after { previous } else { attr };
            row[col] = effective.attribute_cell();
        } else {
            let mosaic = attr.mode == TextMode::Mosaic && is_mosaic_code(b);
            if mosaic && b & 0x20 != 0 {
                // "Held-Mosaic" is the most recent mosaics character with
                // bit 6 = '1' on the row (table 47: columns 2, 3, 6, 7).
                attr.held_mosaic = Some(HeldMosaic {
                    glyph: b,
                    separated: attr.separated,
                });
            }
            row[col] = attr.cell(b, mosaic);
        }
        col += 1;
    }

    for cell in row.iter_mut().skip(col) {
        *cell = attr.cell(b' ', false);
    }

    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_row_is_all_spaces() {
        let row = blank_row();
        assert_eq!(row.len(), GRID_COLS);
        for cell in row {
            assert_eq!(cell.glyph, b' ');
            assert_eq!(cell.fg, TeletextColor::White);
            assert_eq!(cell.bg, TeletextColor::Black);
            assert!(!cell.graphic);
            assert!(!cell.separated);
            assert!(!cell.boxed);
        }
    }

    #[test]
    fn mosaic_pattern_values() {
        assert_eq!(mosaic_pattern(0x20), 0b000000);
        assert_eq!(mosaic_pattern(0x21), 0b000001);
        assert_eq!(mosaic_pattern(0x23), 0b000011);
        assert_eq!(mosaic_pattern(0x2c), 0b001100);
        assert_eq!(mosaic_pattern(0x3c), 0b011100);
        assert_eq!(mosaic_pattern(0x3f), 0b011111);
        assert_eq!(mosaic_pattern(0x60), 0b100000);
        assert_eq!(mosaic_pattern(0x70), 0b110000);
        assert_eq!(mosaic_pattern(0x7c), 0b111100);
        assert_eq!(mosaic_pattern(0x7f), 0b111111);
    }

    #[test]
    fn tti_plain_text_line() {
        let row = parse_tti_line("HELLO");
        assert_eq!(row[0].glyph, b'H');
        assert_eq!(row[1].glyph, b'E');
        assert_eq!(row[4].glyph, b'O');
        assert_eq!(row[5].glyph, b' ');
        assert_eq!(row[0].fg, TeletextColor::White);
        assert!(!row[0].graphic);
    }

    #[test]
    fn tti_alpha_colours() {
        let row = parse_tti_line("\x1bARED\x1bBGREEN\x1bCYELLOW");
        assert_eq!(row[0].fg, TeletextColor::Red);
        assert_eq!(row[3].fg, TeletextColor::Green);
        assert_eq!(row[8].fg, TeletextColor::Yellow);
        assert!(!row[0].graphic);
    }

    #[test]
    fn tti_mosaic_modes() {
        let row = parse_tti_line("\x1bW`ppp\x1bT|||");
        assert!(row[0].graphic);
        assert_eq!(row[0].fg, TeletextColor::White);
        assert_eq!(row[0].glyph, b'`');
        assert!(row[5].graphic);
        assert_eq!(row[5].fg, TeletextColor::Blue);
    }

    #[test]
    fn tti_new_background() {
        let row = parse_tti_line("\x1bD\x1b]\x1bCTEXT");
        assert_eq!(row[0].bg, TeletextColor::Blue);
        assert_eq!(row[0].fg, TeletextColor::Yellow);
        assert_eq!(row[0].glyph, b'T');
        assert!(!row[0].graphic);
    }

    #[test]
    fn tti_truncates_and_pads_with_state() {
        let long = "X".repeat(50);
        let row = parse_tti_line(&long);
        assert_eq!(row.len(), GRID_COLS);
        assert_eq!(row[39].glyph, b'X');

        let row = parse_tti_line("\x1bD\x1b]\x1bCTelefact: World");
        for cell in row.iter().skip(15) {
            assert_eq!(cell.glyph, b' ');
            assert_eq!(cell.bg, TeletextColor::Blue);
            assert_eq!(cell.fg, TeletextColor::Yellow);
        }
    }

    #[test]
    fn put_run_writes_cells_and_keeps_background() {
        let mut row = blank_row();
        fill_bg(&mut row, 0, 10, TeletextColor::Blue);
        put_run(&mut row, 4, "ABC", TeletextColor::Cyan);
        assert_eq!(row[4].glyph, b'A');
        assert_eq!(row[4].fg, TeletextColor::Cyan);
        assert_eq!(row[4].bg, TeletextColor::Blue);
        assert_eq!(row[6].glyph, b'C');
        assert_eq!(row[7].glyph, b' ');
    }

    #[test]
    fn wst_start_of_row_defaults_match_spec() {
        let row = parse_wst_line(b"A");
        let cell = row[0];
        assert_eq!(cell.glyph, b'A');
        assert_eq!(cell.fg, TeletextColor::White);
        assert_eq!(cell.bg, TeletextColor::Black);
        assert!(!cell.graphic);
        assert!(!cell.double_height);
        assert!(!cell.flash);
        assert!(!cell.conceal);
        // 1/9 Contiguous Mosaic Graphics is the start-of-row default.
        assert!(!cell.separated);
        assert!(!cell.boxed);
    }

    #[test]
    fn wst_alpha_colour_codes() {
        // 0x01 = alpha red, 0x07 = alpha white (both Set-After).
        let row = parse_wst_line(&[0x01, b'R', b'E', b'D', 0x07, b'W']);
        assert_eq!(row[0].glyph, b' ');
        assert_eq!(row[0].fg, TeletextColor::White);
        assert_eq!(row[1].glyph, b'R');
        assert_eq!(row[1].fg, TeletextColor::Red);
        assert!(!row[1].graphic);
        assert_eq!(row[5].fg, TeletextColor::White);
    }

    #[test]
    fn wst_mosaic_and_new_background() {
        // 0x12 = mosaic green (Set-After), 0x1D = new background (Set-At).
        let row = parse_wst_line(&[0x12, 0x1d, 0x70, 0x7f]);
        assert_eq!(row[0].glyph, b' ');
        assert_eq!(row[0].fg, TeletextColor::White);
        assert_eq!(row[0].bg, TeletextColor::Black);
        assert_eq!(row[1].bg, TeletextColor::Green);
        assert_eq!(row[2].fg, TeletextColor::Green);
        assert!(row[2].graphic);
        assert_eq!(row[2].glyph, 0x70);
        assert_eq!(row[3].glyph, 0x7f);
    }

    #[test]
    fn wst_set_at_and_set_after_timing() {
        // 0x04 alpha blue (Set-After) -> the control cell keeps the old
        // attributes; 0x1D New Background (Set-At) applies at its own cell.
        let row = parse_wst_line(&[0x04, 0x1d, 0x10, b'X']);
        assert_eq!(row[0].bg, TeletextColor::Black);
        assert_eq!(row[0].fg, TeletextColor::White);
        assert_eq!(row[1].bg, TeletextColor::Blue);
        assert_eq!(row[2].bg, TeletextColor::Blue);
        assert_eq!(row[2].fg, TeletextColor::Blue);
        assert_eq!(row[3].fg, TeletextColor::Black);
        assert_eq!(row[3].bg, TeletextColor::Blue);
    }

    #[test]
    fn wst_double_height_and_conceal() {
        let row = parse_wst_line(&[0x0d, b'B', 0x0c, b'N', 0x18, b'C']);
        // 0x0D is Set-After, so the control cell stays normal height.
        assert!(!row[0].double_height);
        assert!(row[1].double_height);
        assert_eq!(row[1].glyph, b'B');
        assert!(!row[3].double_height);
        assert_eq!(row[3].glyph, b'N');
        assert!(row[5].conceal);
        assert_eq!(row[5].glyph, b'C');
    }

    #[test]
    fn wst_conceal_cleared_by_colour_code() {
        let row = parse_wst_line(&[0x18, b'H', 0x03, b'Y']);
        assert!(!row[0].conceal || row[0].glyph == b' ');
        assert!(row[1].conceal);
        assert_eq!(row[1].glyph, b'H');
        assert_eq!(row[3].fg, TeletextColor::Yellow);
        assert!(!row[3].conceal);
    }

    #[test]
    fn wst_flash_and_box_toggles() {
        let row = parse_wst_line(&[0x08, b'F', 0x09, b'S', 0x0b, b'B', 0x0a, b'E']);
        assert!(row[1].flash);
        assert!(!row[3].flash);
        assert!(row[5].boxed);
        assert!(!row[7].boxed);
    }

    #[test]
    fn wst_contiguous_and_separated_graphics() {
        let row = parse_wst_line(&[0x17, 0x7f, 0x1a, b'B', 0x19, b'C']);
        assert!(row[1].graphic);
        assert!(!row[1].separated);
        assert!(row[3].separated);
        assert!(!row[5].separated);
    }

    #[test]
    fn wst_mosaic_mode_uses_g0_for_columns_4_and_5() {
        let row = parse_wst_line(&[0x17, 0x40, 0x5a, 0x60]);
        assert_eq!(row[1].glyph, b'@');
        assert!(!row[1].graphic);
        assert_eq!(row[2].glyph, b'Z');
        assert!(!row[2].graphic);
        assert_eq!(row[3].glyph, 0x60);
        assert!(row[3].graphic);
    }

    #[test]
    fn wst_hold_mosaics_substitutes_on_control_cells() {
        // 0x17 mosaic white, 0x7F full block, 0x1E hold mosaics,
        // 0x13 mosaic yellow, 0x1C black background, space, release.
        let row = parse_wst_line(&[0x17, 0x7f, 0x1e, 0x13, 0x1c, b' ', 0x1f]);
        assert_eq!(row[1].glyph, 0x7f);
        assert!(row[1].graphic);
        assert_eq!(row[2].glyph, 0x7f);
        assert!(row[2].graphic);
        assert_eq!(row[2].fg, TeletextColor::White);
        assert_eq!(row[3].glyph, 0x7f);
        assert_eq!(row[3].fg, TeletextColor::White);
        assert_eq!(row[4].glyph, 0x7f);
        assert_eq!(row[4].fg, TeletextColor::Yellow);
        // A literal G1 SPACE is a mosaic character, not a control cell, and
        // becomes the most recent mosaic character.
        assert_eq!(row[5].glyph, b' ');
        assert!(row[5].graphic);
        // Release Mosaics is Set-After: its own cell still shows the held
        // character (here the space).
        assert_eq!(row[6].glyph, b' ');
    }

    #[test]
    fn wst_hold_mosaics_release_ends_substitution() {
        let row = parse_wst_line(&[0x17, 0x7f, 0x1e, 0x1f, 0x11, b'X']);
        assert_eq!(row[2].glyph, 0x7f);
        assert!(row[2].graphic);
        // 0x1F is Set-After, so its own cell still displays the held block.
        assert_eq!(row[3].glyph, 0x7f);
        assert!(row[3].graphic);
        assert_eq!(row[4].glyph, b' ');
        assert!(!row[4].graphic);
        // In mosaic mode, 0x40-0x5F fall back to the G0 set.
        assert_eq!(row[5].glyph, b'X');
        assert!(!row[5].graphic);
        assert_eq!(row[5].fg, TeletextColor::Red);
    }

    #[test]
    fn wst_hold_mosaics_keeps_original_separated_form() {
        // Block sent while contiguous, then switched to separated.
        let row = parse_wst_line(&[0x17, 0x7f, 0x1a, 0x1e, 0x1e]);
        assert_eq!(row[3].glyph, 0x7f);
        assert!(!row[3].separated);
        assert_eq!(row[4].glyph, 0x7f);
        assert!(!row[4].separated);

        // Block sent while separated, then switched to contiguous.
        let row = parse_wst_line(&[0x17, 0x1a, 0x7f, 0x1e, 0x19, 0x1e]);
        assert_eq!(row[3].glyph, 0x7f);
        assert!(row[3].separated);
        assert_eq!(row[5].glyph, 0x7f);
        assert!(row[5].separated);
    }

    #[test]
    fn wst_hold_mosaics_not_reset_by_mosaic_colour_change() {
        let row = parse_wst_line(&[0x17, 0x7f, 0x1e, 0x13, 0x1e]);
        assert_eq!(row[2].glyph, 0x7f);
        assert_eq!(row[4].glyph, 0x7f);
        assert!(row[4].graphic);
        assert_eq!(row[4].fg, TeletextColor::Yellow);
    }

    #[test]
    fn wst_hold_mosaics_reset_on_mode_change() {
        let row = parse_wst_line(&[0x17, 0x7f, 0x1e, 0x03, 0x13, 0x1e]);
        assert_eq!(row[2].glyph, 0x7f);
        // 0x03 is Set-After: its own cell still uses the old mosaic state.
        assert_eq!(row[3].glyph, 0x7f);
        // Back in mosaic mode the held character was cleared by the mode
        // change, so Hold Mosaics shows a plain SPACE.
        assert_eq!(row[5].glyph, b' ');
        assert!(!row[5].graphic);
    }

    #[test]
    fn wst_hold_mosaics_reset_on_size_change_only() {
        // Changing Normal -> Double Height clears the held mosaic.
        let row = parse_wst_line(&[0x17, 0x7f, 0x1e, 0x0d, 0x1e]);
        assert_eq!(row[2].glyph, 0x7f);
        assert_eq!(row[4].glyph, b' ');
        assert!(!row[4].graphic);
        assert!(row[4].double_height);

        // Reinforcing the existing size must not clear it.
        let row = parse_wst_line(&[0x17, 0x0d, 0x7f, 0x0d, 0x1e]);
        assert_eq!(row[2].glyph, 0x7f);
        assert!(row[2].double_height);
        assert_eq!(row[4].glyph, 0x7f);
        assert!(row[4].graphic);
        assert!(row[4].double_height);
    }

    #[test]
    fn wst_unsupported_controls_still_occupy_a_cell() {
        // 0x0E (Double Width), 0x0F (Double Size) and 0x1B (ESC) have no
        // Level 1 state response in this core yet, but consume a cell.
        let row = parse_wst_line(&[0x0e, 0x0f, 0x1b, b'Z']);
        assert_eq!(row[0].glyph, b' ');
        assert_eq!(row[1].glyph, b' ');
        assert_eq!(row[2].glyph, b' ');
        assert_eq!(row[3].glyph, b'Z');
        assert_eq!(row[3].fg, TeletextColor::White);
        assert!(!row[3].double_height);
    }
}
