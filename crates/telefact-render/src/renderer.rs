use crate::frame::Frame;
use crate::post::{PostProcess, PostProcessContext};
use fontdue::{Font, FontSettings};
use std::collections::HashMap;
use telefact_core::charset::{latin_g0_char, NationalOption};
use telefact_core::chrome::{compose_screen_with_status, Screen, StatusLine};
use telefact_core::config::BroadcastSettings;
use telefact_core::grid::{mosaic_pattern, Cell, Row, GRID_COLS, SCREEN_ROWS};
use telefact_core::page::TeletextPage;
use thiserror::Error;

/// Modeseven teletext font shipped with the repository (`Assets/Fonts`).
pub const EMBEDDED_FONT: &[u8] = include_bytes!("../../../Assets/Fonts/Modeseven.ttf");

/// Coverage threshold for crisp teletext glyphs (Modeseven is a bitmap-style
/// face, so hard-thresholding avoids blurred edges and preserves palette
/// purity).
const GLYPH_THRESHOLD: u8 = 128;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RenderError {
    #[error("frame dimensions must be exact multiples of the padded {GRID_COLS}x{SCREEN_ROWS} Teletext grid, got {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },
    #[error("cell size must be non-zero")]
    ZeroCellSize,
    #[error("fps must be non-zero")]
    ZeroFps,
    #[error("failed to load font: {0}")]
    Font(String),
}

/// Default black border around the Teletext grid: one cell on every side,
/// matching the thin frame around Ceefax pages.
pub const DEFAULT_PADDING_CELLS: u32 = 1;

/// Renderer geometry and behaviour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderConfig {
    pub cell_width: u32,
    pub cell_height: u32,
    pub fps: u32,
    pub national_option: NationalOption,
    /// When true, concealed text is drawn instead of being rendered as spaces.
    pub reveal_conceal: bool,
    /// Gap (in pixels) left between blocks in separated mosaic mode.
    /// `None` selects a gap of ~5% of the smaller cell dimension (min 1 px).
    pub separated_gap: Option<u32>,
    /// Black border around the 40x25 output grid, measured in whole cells on
    /// every side. Default `1` produces a 42x27 cell frame (1260x972 px at
    /// 30x36 px cells); `0` restores edge-to-edge output (1200x900 px).
    pub padding_cells: u32,
}

impl Default for RenderConfig {
    /// Canonical broadcast geometry: 40x25 cells of 30x36 px (1200x900,
    /// exact 4:3) centred inside a one-cell black border, giving 42x27 cells
    /// = 1260x972 px at 25 fps.
    fn default() -> Self {
        Self {
            cell_width: 30,
            cell_height: 36,
            fps: 25,
            national_option: NationalOption::English,
            reveal_conceal: false,
            separated_gap: None,
            padding_cells: DEFAULT_PADDING_CELLS,
        }
    }
}

impl RenderConfig {
    /// Build from cell dimensions with the default one-cell black border.
    pub fn from_cell_size(
        cell_width: u32,
        cell_height: u32,
        fps: u32,
    ) -> Result<Self, RenderError> {
        Self::from_cell_size_with_padding(cell_width, cell_height, fps, DEFAULT_PADDING_CELLS)
    }

    /// Build from cell dimensions and an explicit border thickness in cells.
    pub fn from_cell_size_with_padding(
        cell_width: u32,
        cell_height: u32,
        fps: u32,
        padding_cells: u32,
    ) -> Result<Self, RenderError> {
        if cell_width == 0 || cell_height == 0 {
            return Err(RenderError::ZeroCellSize);
        }
        if fps == 0 {
            return Err(RenderError::ZeroFps);
        }
        Ok(Self {
            cell_width,
            cell_height,
            fps,
            padding_cells,
            ..Self::default()
        })
    }

    /// Build from a target output frame size (including the default one-cell
    /// border on every side), requiring exact whole-cell multiples.
    pub fn from_frame_size(width: u32, height: u32, fps: u32) -> Result<Self, RenderError> {
        Self::from_frame_size_with_padding(width, height, fps, DEFAULT_PADDING_CELLS)
    }

    /// Build from a total output frame size (including `padding_cells` on
    /// every side), requiring exact whole-cell multiples.
    pub fn from_frame_size_with_padding(
        width: u32,
        height: u32,
        fps: u32,
        padding_cells: u32,
    ) -> Result<Self, RenderError> {
        let total_cols = GRID_COLS as u32 + padding_cells.saturating_mul(2);
        let total_rows = SCREEN_ROWS as u32 + padding_cells.saturating_mul(2);
        if width == 0
            || height == 0
            || !width.is_multiple_of(total_cols)
            || !height.is_multiple_of(total_rows)
        {
            return Err(RenderError::InvalidDimensions { width, height });
        }
        let config = Self::from_cell_size_with_padding(
            width / total_cols,
            height / total_rows,
            fps,
            padding_cells,
        )?;
        Ok(config)
    }

    /// Build from broadcast settings in the shared Telefact config.
    pub fn from_broadcast_settings(settings: &BroadcastSettings) -> Result<Self, RenderError> {
        Self::from_frame_size(settings.width, settings.height, settings.fps)
    }

    /// Width of the active 40x25 Teletext grid, excluding the black border.
    pub fn content_width(&self) -> u32 {
        self.cell_width * GRID_COLS as u32
    }

    /// Height of the active 40x25 Teletext grid, excluding the black border.
    pub fn content_height(&self) -> u32 {
        self.cell_height * SCREEN_ROWS as u32
    }

    /// Pixel offset `(x, y)` of the active grid inside the padded frame.
    pub fn content_origin(&self) -> (u32, u32) {
        (
            self.padding_cells * self.cell_width,
            self.padding_cells * self.cell_height,
        )
    }

    /// Total frame width including the black border.
    pub fn frame_width(&self) -> u32 {
        self.cell_width * (GRID_COLS as u32 + self.padding_cells * 2)
    }

    /// Total frame height including the black border.
    pub fn frame_height(&self) -> u32 {
        self.cell_height * (SCREEN_ROWS as u32 + self.padding_cells * 2)
    }

    /// Frames per flash half-period (about 1 Hz blinking at the configured fps).
    pub fn flash_half_period_frames(&self) -> u64 {
        u64::from((self.fps / 2).max(1))
    }
}

#[derive(Debug, Clone)]
struct GlyphBitmap {
    width: u32,
    height: u32,
    data: Vec<u8>,
    offset_x: i32,
    offset_y: i32,
}

/// Pure-CPU Teletext renderer: 40x25 cells to RGBA frames.
pub struct Renderer {
    config: RenderConfig,
    glyphs: HashMap<char, GlyphBitmap>,
    font_px: f32,
    baseline: i32,
    separated_gap: u32,
    post_processors: Vec<Box<dyn PostProcess>>,
}

impl Renderer {
    pub fn new(config: RenderConfig) -> Result<Self, RenderError> {
        Self::with_font_bytes(config, EMBEDDED_FONT)
    }

    pub fn with_font_bytes(config: RenderConfig, font_bytes: &[u8]) -> Result<Self, RenderError> {
        if config.cell_width == 0 || config.cell_height == 0 {
            return Err(RenderError::ZeroCellSize);
        }
        if config.fps == 0 {
            return Err(RenderError::ZeroFps);
        }
        let font = Font::from_bytes(font_bytes, FontSettings::default())
            .map_err(|err| RenderError::Font(err.to_owned()))?;
        let (font_px, baseline) = compute_font_metrics(&font, &config)?;
        let glyphs = build_glyph_atlas(&font, &config, font_px, baseline);
        let separated_gap = config.separated_gap.unwrap_or_else(|| {
            let smaller = config.cell_width.min(config.cell_height) as f32;
            ((smaller * 0.05).round() as u32).max(1)
        });
        Ok(Self {
            config,
            glyphs,
            font_px,
            baseline,
            separated_gap,
            post_processors: Vec::new(),
        })
    }

    pub fn config(&self) -> &RenderConfig {
        &self.config
    }

    pub fn font_px(&self) -> f32 {
        self.font_px
    }

    pub fn baseline(&self) -> i32 {
        self.baseline
    }

    pub fn add_post_processor(&mut self, processor: Box<dyn PostProcess>) {
        self.post_processors.push(processor);
    }

    pub fn post_processor_count(&self) -> usize {
        self.post_processors.len()
    }

    /// Render a composed 25-row screen.
    pub fn render_screen(&self, screen: &Screen, frame_index: u64) -> Frame {
        self.render_rows(screen.rows(), frame_index)
    }

    /// Compose and render a page with its header/status chrome (blank status
    /// row).
    pub fn render_page(&self, page: &TeletextPage, timestamp: &str, frame_index: u64) -> Frame {
        self.render_page_with_status(page, timestamp, None, frame_index)
    }

    /// Compose and render a page with an optional row-24 status message.
    pub fn render_page_with_status(
        &self,
        page: &TeletextPage,
        timestamp: &str,
        status: Option<&StatusLine>,
        frame_index: u64,
    ) -> Frame {
        let screen = compose_screen_with_status(page, timestamp, status);
        self.render_screen(&screen, frame_index)
    }

    /// Render up to 25 grid rows into a full frame.
    pub fn render_rows(&self, rows: &[Row], frame_index: u64) -> Frame {
        let mut frame = Frame::new(
            self.config.frame_width(),
            self.config.frame_height(),
            [0, 0, 0, 255],
        );
        let cw = self.config.cell_width as i32;
        let ch = self.config.cell_height as i32;
        let (origin_x, origin_y) = self.config.content_origin();
        let origin_x = origin_x as i32;
        let origin_y = origin_y as i32;
        let half_period = self.config.flash_half_period_frames();
        let flash_on = (frame_index / half_period).is_multiple_of(2);
        let reveal_conceal = self.config.reveal_conceal;

        let mut covered_above = [false; GRID_COLS];
        for (row_idx, row) in rows.iter().take(SCREEN_ROWS).enumerate() {
            let mut covered_below = [false; GRID_COLS];
            for col in 0..GRID_COLS {
                if covered_above[col] {
                    continue;
                }
                let cell = &row[col];
                let x = origin_x + col as i32 * cw;
                let y = origin_y + row_idx as i32 * ch;
                let double = cell.double_height;
                if double {
                    covered_below[col] = true;
                }
                let cell_height = if double { ch * 2 } else { ch };
                let bg = cell.bg.to_rgb();
                let bg_rgba = [bg[0], bg[1], bg[2], 255];
                self.fill_content_rect(&mut frame, x, y, cw, cell_height, bg_rgba);

                let flash_hidden = cell.flash && !flash_on;
                let conceal_hidden = cell.conceal && !reveal_conceal;
                if flash_hidden || conceal_hidden {
                    continue;
                }

                let fg = cell.fg.to_rgb();
                let fg_rgba = [fg[0], fg[1], fg[2], 255];
                if cell.graphic {
                    self.draw_mosaic(&mut frame, x, y, cell, cell_height as u32, fg_rgba);
                } else {
                    let glyph = latin_g0_char(cell.glyph, self.config.national_option);
                    if glyph != ' ' {
                        self.draw_glyph(&mut frame, x, y, glyph, fg_rgba, double);
                    }
                }
            }
            covered_above = covered_below;
        }

        let context = PostProcessContext {
            frame_index,
            fps: self.config.fps,
        };
        for processor in &self.post_processors {
            processor.process(&mut frame, &context);
        }
        frame
    }

    /// Fill a rectangle clipped to the active 40x25 Teletext grid so the
    /// surrounding black border is never touched by glyph/mosaic overspill.
    fn fill_content_rect(
        &self,
        frame: &mut Frame,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        rgba: [u8; 4],
    ) {
        let (origin_x, origin_y) = self.config.content_origin();
        let clip_x0 = origin_x as i32;
        let clip_y0 = origin_y as i32;
        let clip_x1 = clip_x0 + self.config.content_width() as i32;
        let clip_y1 = clip_y0 + self.config.content_height() as i32;
        let x0 = x.max(clip_x0);
        let y0 = y.max(clip_y0);
        let x1 = x.saturating_add(width).min(clip_x1);
        let y1 = y.saturating_add(height).min(clip_y1);
        if x1 > x0 && y1 > y0 {
            frame.fill_rect(x0, y0, x1 - x0, y1 - y0, rgba);
        }
    }

    fn draw_mosaic(
        &self,
        frame: &mut Frame,
        x: i32,
        y: i32,
        cell: &Cell,
        cell_height: u32,
        fg: [u8; 4],
    ) {
        let pattern = mosaic_pattern(cell.glyph);
        let w = self.config.cell_width;
        let col_starts = [0u32, w / 2];
        let col_widths = [w / 2, w - w / 2];
        let row_unit = cell_height / 3;
        let row_starts = [0u32, row_unit, row_unit * 2];
        let row_widths = [row_unit, row_unit, cell_height - row_unit * 2];
        let gap = if cell.separated {
            self.separated_gap
                .min(col_widths[0].saturating_sub(1))
                .min(row_widths[0].saturating_sub(1)) as i32
        } else {
            0
        };
        let block_positions = [(0usize, 0usize), (1, 0), (0, 1), (1, 1), (0, 2), (1, 2)];
        for (bit, (bx, by)) in block_positions.iter().enumerate() {
            if pattern & (1 << bit) == 0 {
                continue;
            }
            let bw = col_widths[*bx] as i32 - 2 * gap;
            let bh = row_widths[*by] as i32 - 2 * gap;
            if bw <= 0 || bh <= 0 {
                continue;
            }
            let rx = x + col_starts[*bx] as i32 + gap;
            let ry = y + row_starts[*by] as i32 + gap;
            self.fill_content_rect(frame, rx, ry, bw, bh, fg);
        }
    }

    fn draw_glyph(
        &self,
        frame: &mut Frame,
        cell_x: i32,
        cell_y: i32,
        glyph: char,
        fg: [u8; 4],
        double_height: bool,
    ) {
        let Some(bitmap) = self.glyphs.get(&glyph) else {
            return;
        };
        if bitmap.width == 0 || bitmap.height == 0 {
            return;
        }
        let y_scale = if double_height { 2 } else { 1 };
        let top = cell_y + bitmap.offset_y * y_scale;
        let row_pixels = bitmap.width as usize;
        for gy in 0..bitmap.height {
            let data_row = &bitmap.data[gy as usize * row_pixels..(gy as usize + 1) * row_pixels];
            let ty = top + gy as i32 * y_scale;
            let mut gx = 0usize;
            while gx < row_pixels {
                if data_row[gx] < GLYPH_THRESHOLD {
                    gx += 1;
                    continue;
                }
                let run_start = gx;
                while gx < row_pixels && data_row[gx] >= GLYPH_THRESHOLD {
                    gx += 1;
                }
                self.fill_content_rect(
                    frame,
                    cell_x + bitmap.offset_x + run_start as i32,
                    ty,
                    (gx - run_start) as i32,
                    y_scale,
                    fg,
                );
            }
        }
    }
}

fn compute_font_metrics(font: &Font, config: &RenderConfig) -> Result<(f32, i32), RenderError> {
    let probe = 100.0_f32;
    let line = font
        .horizontal_line_metrics(probe)
        .ok_or_else(|| RenderError::Font("font has no horizontal line metrics".to_owned()))?;
    let line_height = (line.ascent - line.descent + line.line_gap).max(1.0);
    let probe_metrics = font.metrics('M', probe);
    let advance = if probe_metrics.advance_width > 0.0 {
        probe_metrics.advance_width
    } else {
        50.0
    };

    let pad_y = (config.cell_height as f32 * 0.06).max(1.0);
    let pad_x = (config.cell_width as f32 * 0.04).max(1.0);
    let scale_h = (config.cell_height as f32 - 2.0 * pad_y) / line_height;
    let scale_w = (config.cell_width as f32 - 2.0 * pad_x) / advance;
    let scale = scale_h.min(scale_w);
    let px = (probe * scale).max(1.0);

    let scaled_line = font
        .horizontal_line_metrics(px)
        .ok_or_else(|| RenderError::Font("font has no horizontal line metrics".to_owned()))?;
    let scaled_height = scaled_line.ascent - scaled_line.descent + scaled_line.line_gap;
    let baseline =
        ((config.cell_height as f32 - scaled_height) * 0.5 + scaled_line.ascent).round() as i32;
    Ok((px, baseline))
}

fn rasterize_font_glyph(
    font: &Font,
    ch: char,
    config: &RenderConfig,
    font_px: f32,
    baseline: i32,
) -> GlyphBitmap {
    let (metrics, data) = font.rasterize(ch, font_px);
    let pen_x = ((config.cell_width as f32 - metrics.advance_width) * 0.5).round() as i32;
    let offset_x = pen_x + metrics.xmin;
    let offset_y = baseline - (metrics.ymin + metrics.height as i32);
    GlyphBitmap {
        width: metrics.width as u32,
        height: metrics.height as u32,
        data,
        offset_x,
        offset_y,
    }
}

/// Modeseven lacks a handful of ETSI G0 glyphs (arrows, en dash, double
/// vertical bar and filled square). These 8x8 pixel patterns supply them so
/// the full UK English subset renders correctly.
fn fallback_pattern(ch: char) -> Option<[&'static str; 8]> {
    match ch {
        '←' => Some([
            "........", "..#.....", ".##.....", "########", "########", ".##.....", "..#.....",
            "........",
        ]),
        '→' => Some([
            "........", ".....#..", ".....##.", "########", "########", ".....##.", ".....#..",
            "........",
        ]),
        '↑' => Some([
            "...##...", "..####..", ".######.", "########", "...##...", "...##...", "...##...",
            "...##...",
        ]),
        '–' => Some([
            "........", "........", "........", "########", "########", "........", "........",
            "........",
        ]),
        '‖' => Some([
            "..#..#..", "..#..#..", "..#..#..", "..#..#..", "..#..#..", "..#..#..", "..#..#..",
            "..#..#..",
        ]),
        '■' => Some([
            "########", "########", "########", "########", "########", "########", "########",
            "########",
        ]),
        _ => None,
    }
}

fn fallback_bitmap(ch: char, config: &RenderConfig) -> Option<GlyphBitmap> {
    let pattern = fallback_pattern(ch)?;
    // Fit the 8x8 pattern into ~90% of the cell without ever exceeding it,
    // scaling x and y independently so the fallback matches the cell aspect.
    let width = ((config.cell_width * 9) / 10).clamp(1, config.cell_width);
    let height = ((config.cell_height * 9) / 10).clamp(1, config.cell_height);
    let mut data = vec![0u8; (width * height) as usize];
    for ty in 0..height {
        let sy = (ty * 8 / height) as usize;
        for tx in 0..width {
            let sx = (tx * 8 / width) as usize;
            if pattern[sy].as_bytes()[sx] == b'#' {
                data[(ty * width + tx) as usize] = 255;
            }
        }
    }
    Some(GlyphBitmap {
        width,
        height,
        data,
        offset_x: ((config.cell_width - width) / 2) as i32,
        offset_y: ((config.cell_height - height) / 2) as i32,
    })
}

fn build_glyph_atlas(
    font: &Font,
    config: &RenderConfig,
    font_px: f32,
    baseline: i32,
) -> HashMap<char, GlyphBitmap> {
    let mut atlas: HashMap<char, GlyphBitmap> = HashMap::new();
    let bitmap_for = |ch: char| -> GlyphBitmap {
        if ch != ' ' && font.lookup_glyph_index(ch) == 0 {
            if let Some(bitmap) = fallback_bitmap(ch, config) {
                return bitmap;
            }
            // Last-resort fallback so cells never vanish silently.
            return rasterize_font_glyph(font, '?', config, font_px, baseline);
        }
        rasterize_font_glyph(font, ch, config, font_px, baseline)
    };

    for code in 0x20u8..=0x7f {
        let ch = latin_g0_char(code, config.national_option);
        if atlas.contains_key(&ch) {
            continue;
        }
        let bitmap = bitmap_for(ch);
        atlas.insert(ch, bitmap);
    }
    atlas.entry('?').or_insert_with(|| bitmap_for('?'));
    atlas
}

#[cfg(test)]
fn rgba(color: telefact_core::color::TeletextColor) -> [u8; 4] {
    let [r, g, b] = color.to_rgb();
    [r, g, b, 255]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use telefact_core::color::TeletextColor;
    use telefact_core::grid::{blank_row, parse_wst_line, put_run};

    fn small_config() -> RenderConfig {
        RenderConfig::from_cell_size(8, 12, 25).unwrap()
    }

    fn small_unpadded_config() -> RenderConfig {
        RenderConfig::from_cell_size_with_padding(8, 12, 25, 0).unwrap()
    }

    fn renderer() -> Renderer {
        Renderer::new(small_config()).unwrap()
    }

    /// Read a pixel relative to the active grid's top-left corner.
    fn content_pixel(frame: &Frame, config: &RenderConfig, x: u32, y: u32) -> Option<[u8; 4]> {
        let (origin_x, origin_y) = config.content_origin();
        frame.pixel(origin_x + x, origin_y + y)
    }

    /// Content-relative pixel in the default small (8x12) test geometry.
    fn small_pixel(frame: &Frame, x: u32, y: u32) -> Option<[u8; 4]> {
        content_pixel(frame, &small_config(), x, y)
    }

    fn cell_at(frame: &Frame, config: &RenderConfig, col: u32, row: u32) -> [u8; 4] {
        content_pixel(
            frame,
            config,
            col * config.cell_width + 1,
            row * config.cell_height + 1,
        )
        .expect("pixel in bounds")
    }

    fn rows_with(cell: Cell, col: usize, row: usize) -> Vec<Row> {
        let mut rows = vec![blank_row(); SCREEN_ROWS];
        rows[row][col] = cell;
        rows
    }

    #[test]
    fn default_geometry_is_padded_1260x972_at_30x36() {
        let config = RenderConfig::default();
        assert_eq!(config.cell_width, 30);
        assert_eq!(config.cell_height, 36);
        assert_eq!(config.padding_cells, 1);
        assert_eq!(config.content_width(), 1200);
        assert_eq!(config.content_height(), 900);
        assert_eq!(config.content_origin(), (30, 36));
        assert_eq!(config.frame_width(), 1260);
        assert_eq!(config.frame_height(), 972);
        assert_eq!(config.fps, 25);
        // The active 40x25 grid remains exact 4:3 inside the one-cell border.
        assert_eq!(config.content_width() * 3, config.content_height() * 4);

        let from_size = RenderConfig::from_frame_size(1260, 972, 25).unwrap();
        assert_eq!(from_size, config);
        let unpadded = RenderConfig::from_frame_size_with_padding(1200, 900, 25, 0).unwrap();
        assert_eq!(unpadded.cell_width, 30);
        assert_eq!(unpadded.cell_height, 36);
        assert_eq!(unpadded.padding_cells, 0);
        assert_eq!(unpadded.frame_width(), 1200);
        assert_eq!(unpadded.frame_height(), 900);
    }

    #[test]
    fn config_from_broadcast_settings_and_validation() {
        let settings = BroadcastSettings::default();
        let config = RenderConfig::from_broadcast_settings(&settings).unwrap();
        assert_eq!(config.cell_width, 30);
        assert_eq!(config.cell_height, 36);
        assert_eq!(config.padding_cells, 1);
        assert_eq!(config.frame_width(), 1260);
        assert_eq!(config.frame_height(), 972);
        assert_eq!(
            RenderConfig::from_frame_size(1259, 972, 25),
            Err(RenderError::InvalidDimensions {
                width: 1259,
                height: 972
            })
        );
        assert_eq!(
            RenderConfig::from_frame_size(1200, 900, 25),
            Err(RenderError::InvalidDimensions {
                width: 1200,
                height: 900
            })
        );
        assert_eq!(
            RenderConfig::from_cell_size(0, 10, 25),
            Err(RenderError::ZeroCellSize)
        );
        assert_eq!(
            RenderConfig::from_cell_size(10, 10, 0),
            Err(RenderError::ZeroFps)
        );
    }

    #[test]
    fn renderer_builds_from_embedded_font() {
        let r = renderer();
        assert_eq!(r.post_processor_count(), 0);
        assert!(r.font_px() > 1.0);
        // Default sample page renders at padded broadcast size without error.
        let big = Renderer::new(RenderConfig::default()).unwrap();
        let page = TeletextPage::default_sample();
        let frame = big.render_page(&page, "22 Dec 12:00", 0);
        assert_eq!(frame.width(), 1260);
        assert_eq!(frame.height(), 972);
    }

    #[test]
    fn default_frame_has_black_border_on_every_side() {
        let config = small_config();
        let frame_size = (
            config.frame_width(),
            config.frame_height(),
            config.content_width(),
            config.content_height(),
            config.content_origin(),
        );
        assert_eq!(frame_size, (336, 324, 320, 300, (8, 12)));

        // Paint every active cell blue so any border bleed or offset error is
        // visible against the black canvas.
        let mut rows = vec![blank_row(); SCREEN_ROWS];
        for row in &mut rows {
            for cell in row.iter_mut() {
                cell.bg = TeletextColor::Blue;
            }
        }
        let frame = Renderer::new(config.clone()).unwrap().render_rows(&rows, 0);
        let (origin_x, origin_y) = config.content_origin();
        let content_x1 = origin_x + config.content_width();
        let content_y1 = origin_y + config.content_height();
        let blue = rgba(TeletextColor::Blue);
        let black = [0, 0, 0, 255];
        for y in 0..frame.height() {
            for x in 0..frame.width() {
                let inside = x >= origin_x && x < content_x1 && y >= origin_y && y < content_y1;
                assert_eq!(
                    frame.pixel(x, y),
                    Some(if inside { blue } else { black }),
                    "unexpected colour at ({x},{y})"
                );
            }
        }
    }

    #[test]
    fn zero_padding_renders_edge_to_edge() {
        let config = small_unpadded_config();
        assert_eq!(config.content_origin(), (0, 0));
        assert_eq!(config.frame_width(), 320);
        assert_eq!(config.frame_height(), 300);

        let mut rows = vec![blank_row(); SCREEN_ROWS];
        for row in &mut rows {
            for cell in row.iter_mut() {
                cell.bg = TeletextColor::Red;
            }
        }
        let frame = Renderer::new(config).unwrap().render_rows(&rows, 0);
        assert_eq!(frame.width(), 320);
        assert_eq!(frame.height(), 300);
        assert_eq!(frame.pixel(0, 0), Some([255, 0, 0, 255]));
        assert_eq!(frame.pixel(319, 299), Some([255, 0, 0, 255]));
    }

    #[test]
    fn content_is_clipped_so_double_height_cannot_reach_border() {
        let config = small_config();
        let (origin_x, origin_y) = config.content_origin();
        let mut rows = vec![blank_row(); SCREEN_ROWS];
        rows[SCREEN_ROWS - 1][0] = Cell {
            glyph: 0x7f,
            fg: TeletextColor::Red,
            bg: TeletextColor::Black,
            graphic: true,
            double_height: true,
            ..Cell::blank()
        };
        let frame = Renderer::new(config.clone()).unwrap().render_rows(&rows, 0);
        let content_bottom = origin_y + config.content_height();
        // Double-height row 24 tries to extend into the bottom border; clip it.
        assert_eq!(
            content_pixel(&frame, &config, 0, config.content_height() - 1),
            Some([255, 0, 0, 255])
        );
        assert_eq!(frame.pixel(origin_x, content_bottom), Some([0, 0, 0, 255]));
        assert_eq!(
            frame.pixel(origin_x, config.frame_height() - 1),
            Some([0, 0, 0, 255])
        );
    }

    #[test]
    fn header_and_blank_status_chrome_use_palette_colours() {
        let config = RenderConfig::from_cell_size(10, 12, 25).unwrap();
        let r = Renderer::new(config.clone()).unwrap();
        let page = TeletextPage::default_sample();
        let frame = r.render_page(&page, "22 Dec 12:00", 0);
        // Header row 0, column 7 is the red service block.
        assert_eq!(cell_at(&frame, &config, 8, 0), rgba(TeletextColor::Red));
        // Row 24 is blank unless a transient status message is supplied.
        assert_eq!(cell_at(&frame, &config, 0, 24), [0, 0, 0, 255]);
        assert_eq!(cell_at(&frame, &config, 8, 24), [0, 0, 0, 255]);
    }

    #[test]
    fn status_message_draws_on_row_24_without_a_service_bar() {
        let config = RenderConfig::from_cell_size(10, 12, 25).unwrap();
        let r = Renderer::new(config.clone()).unwrap();
        let page = TeletextPage::default_sample();
        let status = StatusLine::alert("Skyfeed and Telefact are products of Leak Technologies");
        let frame = r.render_page_with_status(&page, "22 Dec 12:00", Some(&status), 0);
        let (origin_x, origin_y) = config.content_origin();
        let row_y = origin_y + 24 * config.cell_height;
        let has_yellow_glyph = (0..config.cell_width).any(|x| {
            (0..config.cell_height)
                .any(|y| frame.pixel(origin_x + x, row_y + y) == Some(rgba(TeletextColor::Yellow)))
        });
        assert!(has_yellow_glyph, "status message should render yellow text");
        let has_green_bar = (0..config.content_width()).any(|x| {
            (0..config.cell_height)
                .any(|y| frame.pixel(origin_x + x, row_y + y) == Some(rgba(TeletextColor::Green)))
        });
        assert!(
            !has_green_bar,
            "status row has no permanent green service bar"
        );
        let screen = compose_screen_with_status(
            &page,
            "22 Dec 12:00",
            Some(&StatusLine::notice("Feed updated")),
        );
        let row_text: String = screen
            .row(SCREEN_ROWS - 1)
            .unwrap()
            .iter()
            .map(|cell| cell.glyph as char)
            .collect();
        assert!(row_text.starts_with("Feed updated"));
    }

    #[test]
    fn background_fills_cell_and_placeholder_is_black() {
        let config = small_config();
        let r = renderer();
        let frame = r.render_rows(&[blank_row()], 0);
        assert_eq!(small_pixel(&frame, 0, 0), Some([0, 0, 0, 255]));

        let mut rows = vec![blank_row(); SCREEN_ROWS];
        for cell in rows[2].iter_mut() {
            cell.bg = TeletextColor::Blue;
        }
        let frame = r.render_rows(&rows, 0);
        assert_eq!(cell_at(&frame, &config, 0, 2), rgba(TeletextColor::Blue));
        assert_eq!(cell_at(&frame, &config, 39, 2), rgba(TeletextColor::Blue));
        assert_eq!(cell_at(&frame, &config, 0, 1), [0, 0, 0, 255]);
    }

    #[test]
    fn alpha_glyph_draws_foreground_pixels_inside_cell() {
        let config = small_config();
        let r = renderer();
        let mut row = blank_row();
        put_run(&mut row, 0, "A", TeletextColor::Yellow);
        row[0].bg = TeletextColor::Blue;
        let rows = vec![row];
        let frame = r.render_rows(&rows, 0);
        let fg = rgba(TeletextColor::Yellow);
        let bg = rgba(TeletextColor::Blue);
        let mut fg_count = 0;
        let mut bg_count = 0;
        for y in 0..12 {
            for x in 0..8 {
                let px = content_pixel(&frame, &config, x, y).unwrap();
                if px == fg {
                    fg_count += 1;
                } else if px == bg {
                    bg_count += 1;
                } else {
                    panic!("unexpected colour {px:?} at ({x},{y})");
                }
            }
        }
        assert!(fg_count > 0, "glyph should draw foreground pixels");
        assert!(bg_count > 0, "glyph should leave background pixels");
    }

    #[test]
    fn uk_national_glyphs_are_rendered() {
        let config = small_config();
        let r = renderer();
        let mut row = blank_row();
        // 0x23 = £ in the English national option subset.
        row[0] = Cell {
            glyph: 0x23,
            fg: TeletextColor::Yellow,
            bg: TeletextColor::Black,
            ..Cell::blank()
        };
        let frame = r.render_rows(&[row], 0);
        let fg = rgba(TeletextColor::Yellow);
        let count = (0..12)
            .flat_map(|y| (0..8).map(move |x| (x, y)))
            .filter(|&(x, y)| content_pixel(&frame, &config, x, y) == Some(fg))
            .count();
        assert!(count > 0, "pound glyph must render visible pixels");
        // Every UK special has an atlas entry.
        for code in [
            0x23u8, 0x5b, 0x5c, 0x5d, 0x5e, 0x5f, 0x60, 0x7b, 0x7c, 0x7d, 0x7e, 0x7f,
        ] {
            let ch = latin_g0_char(code, NationalOption::English);
            assert!(r.glyphs.contains_key(&ch), "missing glyph for {ch:?}");
        }
    }

    #[test]
    fn contiguous_full_block_fills_entire_cell() {
        let config = small_config();
        let r = renderer();
        let cell = Cell {
            glyph: 0x7f,
            fg: TeletextColor::Red,
            bg: TeletextColor::Black,
            graphic: true,
            ..Cell::blank()
        };
        let frame = r.render_rows(&rows_with(cell, 0, 0), 0);
        for y in 0..12 {
            for x in 0..8 {
                assert_eq!(content_pixel(&frame, &config, x, y), Some([255, 0, 0, 255]));
            }
        }
    }

    #[test]
    fn partial_mosaic_maps_bits_to_six_blocks() {
        let config = small_config();
        let r = renderer();
        // 0x21 => bit 0 only = top-left block.
        let cell = Cell {
            glyph: 0x21,
            fg: TeletextColor::Yellow,
            bg: TeletextColor::Blue,
            graphic: true,
            ..Cell::blank()
        };
        let frame = r.render_rows(&rows_with(cell, 0, 0), 0);
        assert_eq!(
            content_pixel(&frame, &config, 0, 0),
            Some([255, 255, 0, 255])
        );
        assert_eq!(
            content_pixel(&frame, &config, 3, 3),
            Some([255, 255, 0, 255])
        );
        assert_eq!(content_pixel(&frame, &config, 4, 0), Some([0, 0, 255, 255]));
        assert_eq!(content_pixel(&frame, &config, 0, 4), Some([0, 0, 255, 255]));
    }

    #[test]
    fn separated_mosaics_leave_a_background_gap() {
        let config = small_config();
        let r = renderer();
        let contiguous = Cell {
            glyph: 0x3f,
            fg: TeletextColor::Red,
            bg: TeletextColor::Black,
            graphic: true,
            separated: false,
            ..Cell::blank()
        };
        let separated = Cell {
            separated: true,
            ..contiguous
        };
        let frame_c = r.render_rows(&rows_with(contiguous, 0, 0), 0);
        let frame_s = r.render_rows(&rows_with(separated, 0, 0), 0);
        assert_eq!(
            content_pixel(&frame_c, &config, 0, 0),
            Some([255, 0, 0, 255])
        );
        assert_eq!(content_pixel(&frame_s, &config, 0, 0), Some([0, 0, 0, 255]));
        assert_eq!(
            content_pixel(&frame_s, &config, 1, 1),
            Some([255, 0, 0, 255])
        );
        // Centre gap between block columns.
        assert_eq!(content_pixel(&frame_s, &config, 4, 0), Some([0, 0, 0, 255]));
    }

    #[test]
    fn double_height_stretches_over_following_row_and_ignores_it() {
        let config = small_config();
        let r = renderer();
        let mut rows = vec![blank_row(); SCREEN_ROWS];
        rows[0][0] = Cell {
            glyph: 0x7f,
            fg: TeletextColor::Red,
            bg: TeletextColor::Black,
            graphic: true,
            double_height: true,
            ..Cell::blank()
        };
        rows[1][0] = Cell {
            glyph: 0x7f,
            fg: TeletextColor::Green,
            bg: TeletextColor::Blue,
            graphic: true,
            ..Cell::blank()
        };
        // Neighbouring columns on row 1 must still render normally.
        rows[1][1] = Cell {
            glyph: 0x7f,
            fg: TeletextColor::Green,
            bg: TeletextColor::Blue,
            graphic: true,
            ..Cell::blank()
        };
        rows[1][2] = Cell {
            bg: TeletextColor::Blue,
            ..Cell::blank()
        };
        let frame = r.render_rows(&rows, 0);
        assert_eq!(content_pixel(&frame, &config, 0, 0), Some([255, 0, 0, 255]));
        assert_eq!(
            content_pixel(&frame, &config, 0, 12),
            Some([255, 0, 0, 255])
        );
        assert_eq!(
            content_pixel(&frame, &config, 0, 23),
            Some([255, 0, 0, 255])
        );
        assert_eq!(
            content_pixel(&frame, &config, 8, 12),
            Some([0, 255, 0, 255])
        );
        assert_eq!(
            content_pixel(&frame, &config, 8, 13),
            Some([0, 255, 0, 255])
        );
        assert_eq!(
            content_pixel(&frame, &config, 16, 12),
            Some([0, 0, 255, 255])
        );
    }

    #[test]
    fn parser_double_height_renders_stretched_to_next_row() {
        let config = small_config();
        let r = renderer();
        let row = parse_wst_line(&[0x17, 0x0d, 0x7f]);
        let mut rows = vec![blank_row(); SCREEN_ROWS];
        rows[0] = row;
        let frame = r.render_rows(&rows, 0);
        // Cell 2 (col 2) has double height full mosaic.
        assert_eq!(
            content_pixel(&frame, &config, 2 * 8, 12),
            Some([255, 255, 255, 255])
        );
        // Cell 2 in the next row is fully covered.
        assert_eq!(
            content_pixel(&frame, &config, 2 * 8 + 7, 23),
            Some([255, 255, 255, 255])
        );
    }

    #[test]
    fn flash_cells_toggle_on_frame_clock() {
        let r = renderer();
        let config = r.config().clone();
        let cell = Cell {
            glyph: 0x7f,
            fg: TeletextColor::Yellow,
            bg: TeletextColor::Blue,
            graphic: true,
            flash: true,
            ..Cell::blank()
        };
        let rows = rows_with(cell, 0, 0);
        let half = r.config().flash_half_period_frames();
        assert_eq!(
            content_pixel(&r.render_rows(&rows, 0), &config, 0, 0),
            Some([255, 255, 0, 255])
        );
        assert_eq!(
            content_pixel(&r.render_rows(&rows, half), &config, 0, 0),
            Some([0, 0, 255, 255])
        );
        assert_eq!(
            content_pixel(&r.render_rows(&rows, half * 2), &config, 0, 0),
            Some([255, 255, 0, 255])
        );
    }

    #[test]
    fn conceal_hides_text_until_revealed() {
        let config = small_config();
        let mut row = blank_row();
        row[0] = Cell {
            glyph: b'A',
            fg: TeletextColor::Yellow,
            bg: TeletextColor::Blue,
            conceal: true,
            ..Cell::blank()
        };
        let rows = vec![row];
        let hidden = renderer().render_rows(&rows, 0);
        let fg = [255, 255, 0, 255];
        let bg = [0, 0, 255, 255];
        assert!((0..12)
            .flat_map(|y| (0..8).map(move |x| (x, y)))
            .all(|(x, y)| content_pixel(&hidden, &config, x, y) == Some(bg)));

        let mut revealed_config = config.clone();
        revealed_config.reveal_conceal = true;
        let revealed = Renderer::new(revealed_config.clone())
            .unwrap()
            .render_rows(&rows, 0);
        assert!((0..12)
            .flat_map(|y| (0..8).map(move |x| (x, y)))
            .any(|(x, y)| content_pixel(&revealed, &revealed_config, x, y) == Some(fg)));
    }

    struct RecordingPost {
        last_frame: AtomicU64,
        colour: [u8; 4],
    }

    impl PostProcess for RecordingPost {
        fn process(&self, frame: &mut Frame, context: &PostProcessContext) {
            self.last_frame.store(context.frame_index, Ordering::SeqCst);
            frame.fill_rect(0, 0, 1, 1, self.colour);
        }
    }

    #[test]
    fn post_process_hook_runs_with_frame_context() {
        let mut r = renderer();
        r.add_post_processor(Box::new(RecordingPost {
            last_frame: AtomicU64::new(0),
            colour: [1, 2, 3, 255],
        }));
        assert_eq!(r.post_processor_count(), 1);
        let frame = r.render_rows(&[blank_row()], 42);
        assert_eq!(frame.width(), 336);
        assert_eq!(frame.height(), 324);
        // Post-processors see the whole padded frame, including the border.
        assert_eq!(frame.pixel(0, 0), Some([1, 2, 3, 255]));
        assert_eq!(frame.pixel(1, 0), Some([0, 0, 0, 255]));
        assert_eq!(frame.pixel(8, 12), Some([0, 0, 0, 255]));
    }

    #[test]
    fn atlas_covers_every_english_g0_glyph() {
        let r = renderer();
        for code in 0x21u8..=0x7f {
            let ch = latin_g0_char(code, NationalOption::English);
            let bitmap = r
                .glyphs
                .get(&ch)
                .unwrap_or_else(|| panic!("missing {ch:?}"));
            assert!(
                bitmap.width > 0
                    && bitmap.height > 0
                    && bitmap.data.iter().any(|&v| v >= GLYPH_THRESHOLD),
                "glyph {ch:?} has no visible coverage"
            );
        }
    }

    #[test]
    fn fallback_glyphs_render_visible_pixels() {
        let r = renderer();
        for ch in ['←', '→', '↑', '–', '‖', '■'] {
            let bitmap = r
                .glyphs
                .get(&ch)
                .unwrap_or_else(|| panic!("missing {ch:?}"));
            assert!(bitmap.width > 0 && bitmap.height > 0);
            assert!(bitmap.data.iter().any(|&v| v >= GLYPH_THRESHOLD));
        }
        // Filled square fallback fills the cell's central block.
        let cell = Cell {
            glyph: 0x7f,
            fg: TeletextColor::Magenta,
            bg: TeletextColor::Black,
            ..Cell::blank()
        };
        let config = small_config();
        let frame = r.render_rows(&rows_with(cell, 0, 0), 0);
        // 0x7F maps to U+25A0 in the English subset and draws via fallback.
        assert_eq!(
            content_pixel(&frame, &config, 4, 6),
            Some([255, 0, 255, 255])
        );
    }

    #[test]
    fn default_atlas_fits_inside_cells() {
        let r = Renderer::new(RenderConfig::default()).unwrap();
        let mut outside = Vec::new();
        for (&ch, bitmap) in &r.glyphs {
            if ch == ' ' || bitmap.width == 0 || bitmap.height == 0 {
                continue;
            }
            if bitmap.offset_x < 0
                || bitmap.offset_y < 0
                || bitmap.offset_x as u32 + bitmap.width > r.config().cell_width
                || bitmap.offset_y as u32 + bitmap.height > r.config().cell_height
            {
                outside.push((
                    ch,
                    bitmap.offset_x,
                    bitmap.offset_y,
                    bitmap.width,
                    bitmap.height,
                ));
            }
        }
        assert!(outside.is_empty(), "glyphs outside cell: {outside:?}");
    }

    #[test]
    fn fallback_glyphs_fit_tiny_cells() {
        let r = Renderer::new(RenderConfig::from_cell_size(4, 4, 25).unwrap()).unwrap();
        for ch in ['←', '→', '↑', '–', '‖', '■'] {
            let bitmap = r.glyphs.get(&ch).unwrap();
            assert!(bitmap.width > 0 && bitmap.height > 0);
            assert!(bitmap.width <= 4 && bitmap.height <= 4);
            assert!(bitmap.offset_x >= 0 && bitmap.offset_y >= 0);
        }
    }

    #[test]
    fn invalid_font_bytes_report_font_error() {
        let err = Renderer::with_font_bytes(RenderConfig::default(), b"not a font");
        assert!(matches!(err, Err(RenderError::Font(_))));
    }
}
