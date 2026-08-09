use crate::colors;
use crate::config::ConfigSettings;
use crate::effects::Effects;
use crate::page::{self, TeletextPage, TeletextColor};

#[cfg(feature = "rss")]
use crate::rss;
#[cfg(feature = "rss")]
use crate::templates::IndexSection;

#[cfg(feature = "music")]
use crate::music::MusicManager;

const COLS: u32 = 40;
const ROWS: u32 = 25;
const BORDER: f32 = 20.0;

pub struct TelefactApp {
    pages: Vec<TeletextPage>,
    current_index: usize,
    #[cfg_attr(not(feature = "rss"), allow(dead_code))]
    page_source: String,
    effects: Effects,
    frame_count: u32,
    rolling_scanline_y: i32,
    last_cycle_frame: u32,
    #[cfg(feature = "rss")]
    rss_urls: Vec<String>,
    #[cfg(feature = "rss")]
    rss_page_start: u16,
    #[cfg(feature = "rss")]
    feed_status: String,
    needs_init: bool,
    #[cfg(feature = "music")]
    music: Option<MusicManager>,
    #[cfg_attr(not(feature = "music"), allow(dead_code))]
    music_enabled: bool,
}

impl TelefactApp {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let config = ConfigSettings::load();
        let music_enabled = config.enable_music;

        Self {
            pages: vec![TeletextPage::default_sample()],
            current_index: 0,
            page_source: "TELEFACT".to_owned(),
            effects: Effects::new(
                &config.effects,
                COLS,
                ROWS,
                config.cell_width,
                config.cell_height,
            ),
            frame_count: 0,
            rolling_scanline_y: 0,
            last_cycle_frame: 0,
            #[cfg(feature = "rss")]
            rss_urls: config.rss_feeds.clone(),
            #[cfg(feature = "rss")]
            rss_page_start: config.rss_page_start,
            #[cfg(feature = "rss")]
            feed_status: String::new(),
            needs_init: true,
            #[cfg(feature = "music")]
            music: None,
            music_enabled,
        }
    }

    fn do_init(&mut self) {
        self.needs_init = false;

        #[cfg(feature = "rss")]
        if !self.rss_urls.is_empty() {
            self.load_all_feeds();
        }

        #[cfg(feature = "music")]
        if self.music_enabled {
            self.music = MusicManager::new();
            if let Some(ref mut m) = self.music {
                m.play();
            }
        }
    }

    #[cfg(feature = "rss")]
    fn load_all_feeds(&mut self) {
        let mut feed_pages: Vec<TeletextPage> = Vec::new();
        let mut sections: Vec<IndexSection> = Vec::new();
        let mut status_parts: Vec<String> = Vec::new();

        for (i, url) in self.rss_urls.iter().enumerate() {
            let start = self.rss_page_start + (i as u16 * 100);
            match rss::fetch_feed(url) {
                Ok(feed) => {
                    let count = feed.items.len();
                    let pages = rss::feed_to_pages(&feed, start);
                    feed_pages.extend(pages);

                    let label = if feed.title.is_empty() {
                        "RSS SECTION".to_owned()
                    } else {
                        feed.title.clone()
                    };
                    let headline = feed
                        .items
                        .first()
                        .map(|item| item.title.clone())
                        .unwrap_or_default();
                    sections.push(IndexSection::new(&label, start + 1, &headline));

                    status_parts.push(format!("{}: {} items", feed.title, count));
                    println!("[RSS] Fetched {}: {} items \u{2192} pages {}-{}", url, count, start, start + count as u16 - 1);
                }
                Err(e) => {
                    eprintln!("[RSS] Failed to fetch {}: {e}", url);
                    status_parts.push(format!("Error: {}", truncate(url, 30)));
                }
            }
        }

        let mut all_pages: Vec<TeletextPage> = Vec::new();
        if !sections.is_empty() {
            let index_pages = crate::templates::build_index(&sections, self.rss_page_start);
            all_pages.extend(index_pages);
        }
        all_pages.extend(feed_pages);

        if !all_pages.is_empty() {
            self.pages = all_pages;
            self.page_source = "RSS".to_owned();
        }

        self.feed_status = status_parts.join(" | ");
        if self.feed_status.is_empty() {
            self.feed_status = "No feeds configured".to_owned();
        }
    }

    fn current_page(&self) -> &TeletextPage {
        &self.pages[self.current_index]
    }

    fn next_page(&mut self) {
        self.current_index = (self.current_index + 1) % self.pages.len();
    }

    fn prev_page(&mut self) {
        if self.current_index == 0 {
            self.current_index = self.pages.len() - 1;
        } else {
            self.current_index -= 1;
        }
    }

    #[allow(dead_code)]
    fn goto_page(&mut self, num: u16) {
        if let Some(idx) = self.pages.iter().position(|p| p.page_number == num) {
            self.current_index = idx;
        }
    }
}

#[allow(dead_code)]
fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max { s } else { &s[..max] }
}

fn teletext_color_to_egui(c: TeletextColor) -> egui::Color32 {
    colors::to_color32(c.to_rgb())
}

fn draw_rect(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    painter.rect_filled(rect, 0.0, color);
}

/// Paint one mosaic graphic cell as up to six sub-blocks.
///
/// Bit 0 = top-left, bit 1 = top-right, bit 2 = middle-left,
/// bit 3 = middle-right, bit 4 = bottom-left, bit 5 = bottom-right.
fn draw_mosaic_cell(
    painter: &egui::Painter,
    cell: egui::Rect,
    pattern: u8,
    color: egui::Color32,
) {
    let sub_w = cell.width() / 2.0;
    let third = 1.0 / 3.0;
    let bands: [(f32, f32); 3] = [(0.0, third), (third, third * 2.0), (third * 2.0, 1.0)];
    for bit in 0..6u8 {
        if pattern & (1 << bit) != 0 {
            let row = (bit / 2) as usize;
            let col = (bit % 2) as usize;
            let (y0, y1) = bands[row];
            let rect = egui::Rect::from_min_size(
                egui::pos2(
                    cell.min.x + col as f32 * sub_w,
                    cell.min.y + y0 * cell.height(),
                ),
                egui::vec2(sub_w, (y1 - y0) * cell.height()),
            );
            painter.rect_filled(rect, 0.0, color);
        }
    }
}

impl eframe::App for TelefactApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 1.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.needs_init {
            self.do_init();
        }

        ctx.request_repaint();

        ctx.input(|i| {
            for event in &i.raw.events {
                if let egui::Event::Key { key, pressed: true, .. } = event {
                    match key {
                        egui::Key::ArrowRight | egui::Key::ArrowDown | egui::Key::Space => {
                            self.next_page();
                        }
                        egui::Key::ArrowLeft | egui::Key::ArrowUp => {
                            self.prev_page();
                        }
                        _ => {}
                    }
                    #[cfg(feature = "music")]
                    if self.music_enabled {
                        match key {
                            egui::Key::M => {
                                if let Some(ref mut m) = self.music {
                                    m.stop();
                                }
                                self.music_enabled = false;
                                println!("[Music] Stopped");
                            }
                            egui::Key::N => {
                                if let Some(ref mut m) = self.music {
                                    m.next_track();
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        });

        const CYCLE_INTERVAL: u32 = 600;
        if self.pages.len() > 1
            && self.frame_count.wrapping_sub(self.last_cycle_frame) >= CYCLE_INTERVAL
        {
            self.next_page();
            self.last_cycle_frame = self.frame_count;
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            let available = ui.available_size();
            let (response, painter) =
                ui.allocate_painter(available, egui::Sense::hover());
            let screen = response.rect;

            let cols = COLS as usize;
            let rows = ROWS as usize;

            let cell_h = screen.height() / rows as f32;
            let cell_w = screen.width() / cols as f32;
            let font_size = cell_h * 0.85;
            let mono = egui::FontId::new(font_size, egui::FontFamily::Monospace);

            let black = egui::Color32::BLACK;
            let white = teletext_color_to_egui(TeletextColor::White);
            let green = teletext_color_to_egui(TeletextColor::Green);
            let yellow = teletext_color_to_egui(TeletextColor::Yellow);
            let red = teletext_color_to_egui(TeletextColor::Red);

            painter.rect_filled(screen, 0.0, black);

            let page = self.current_page();

            let row_height = cell_h;
            let text_y_offset = (row_height - font_size) * 0.5;

            let header_y = screen.top();
            let cl = screen.left();

            let page_str = format!("  P{:03}", page.page_number);
            let service_str = "  Telefact  ";
            let now = chrono::Local::now();
            let is_grid_page = !page.rows.is_empty();
            let (indicator_str, timestamp_str, timestamp_col) = if is_grid_page {
                (
                    if page.sub_page > 1 {
                        format!("{:03}/{}", page.page_number, page.sub_page)
                    } else {
                        format!("{:03}", page.page_number)
                    },
                    now.format("%d %b %H:%M").to_string(),
                    26.0,
                )
            } else {
                (
                    format!("{:03}", page.page_number),
                    now.format("%b %d %H:%M:%S").to_string(),
                    24.0,
                )
            };

            painter.text(
                egui::pos2(cl, header_y + text_y_offset),
                egui::Align2::LEFT_TOP,
                &page_str,
                mono.clone(),
                white,
            );

            let service_col = 7.0;
            let service_rect = egui::Rect::from_min_size(
                egui::pos2(cl + service_col * cell_w, header_y),
                egui::vec2(12.0 * cell_w, row_height),
            );
            draw_rect(&painter, service_rect, red);
            painter.text(
                egui::pos2(cl + service_col * cell_w, header_y + text_y_offset),
                egui::Align2::LEFT_TOP,
                service_str,
                mono.clone(),
                yellow,
            );

            painter.text(
                egui::pos2(cl + cell_w * 20.0, header_y + text_y_offset),
                egui::Align2::LEFT_TOP,
                &indicator_str,
                mono.clone(),
                white,
            );

            painter.text(
                egui::pos2(cl + timestamp_col * cell_w, header_y + text_y_offset),
                egui::Align2::LEFT_TOP,
                &timestamp_str,
                mono.clone(),
                yellow,
            );

            let content_top = header_y + row_height;

            if page.rows.is_empty() {
                let max_content_rows = rows - 2;

                for (i, line) in page.content.iter().enumerate().take(max_content_rows) {
                    let y = content_top + (i as f32 * row_height);
                    let fg = teletext_color_to_egui(line.fg);
                    let text = format!("{:<width$}", line.text, width = cols);
                    painter.text(
                        egui::pos2(cl + 1.0, y + text_y_offset),
                        egui::Align2::LEFT_TOP,
                        &text,
                        mono.clone(),
                        fg,
                    );
                }

                for panel in &page.panels {
                let panel_lines = &panel.lines;
                let panel_display_rows = panel_lines.len() + 2;
                let py = content_top + (panel.start_row as f32 * row_height);
                let ph = panel_display_rows as f32 * row_height;
                let pw = screen.width() - (BORDER * 2.0);
                let border_color = teletext_color_to_egui(panel.border_color);

                let box_rect = egui::Rect::from_min_size(
                    egui::pos2(cl + BORDER, py),
                    egui::vec2(pw, ph),
                );

                if let Some(fill) = panel.fill_color {
                    draw_rect(&painter, box_rect, teletext_color_to_egui(fill));
                }

                let top_line_y = py;
                let top_line = egui::Rect::from_min_size(
                    egui::pos2(cl + BORDER, top_line_y),
                    egui::vec2(pw, 2.0),
                );
                draw_rect(&painter, top_line, border_color);

                let bot_line_y = py + ph - 2.0;
                let bot_line = egui::Rect::from_min_size(
                    egui::pos2(cl + BORDER, bot_line_y),
                    egui::vec2(pw, 2.0),
                );
                draw_rect(&painter, bot_line, border_color);

                let left_line = egui::Rect::from_min_size(
                    egui::pos2(cl + BORDER, py),
                    egui::vec2(2.0, ph),
                );
                draw_rect(&painter, left_line, border_color);

                let right_line = egui::Rect::from_min_size(
                    egui::pos2(cl + BORDER + pw - 2.0, py),
                    egui::vec2(2.0, ph),
                );
                draw_rect(&painter, right_line, border_color);

                for (j, line) in panel_lines.iter().enumerate() {
                    let ly = py + row_height + (j as f32 * row_height);
                    let fg = teletext_color_to_egui(line.fg);
                    let text = format!("{:<width$}", line.text, width = cols - 2);
                    painter.text(
                        egui::pos2(cl + BORDER + 6.0, ly + text_y_offset),
                        egui::Align2::LEFT_TOP,
                        &text,
                        mono.clone(),
                        fg,
                    );
                }
            }
            } else {
                for (r, row_cells) in page.rows.iter().enumerate() {
                    let y = content_top + (r as f32 * row_height);
                    for (c, cell) in row_cells.iter().enumerate() {
                        let x = cl + (c as f32 * cell_w);
                        let cell_rect = egui::Rect::from_min_size(
                            egui::pos2(x, y),
                            egui::vec2(cell_w, row_height),
                        );

                        let bg = teletext_color_to_egui(cell.bg);
                        if cell.bg != TeletextColor::Black {
                            draw_rect(&painter, cell_rect, bg);
                        }

                        let fg = teletext_color_to_egui(cell.fg);
                        if cell.graphic {
                            draw_mosaic_cell(
                                &painter,
                                cell_rect,
                                page::mosaic_pattern(cell.glyph),
                                fg,
                            );
                        } else if cell.glyph != b' ' {
                            let ch = cell.glyph as char;
                            painter.text(
                                egui::pos2(x, y + text_y_offset),
                                egui::Align2::LEFT_TOP,
                                ch.to_string(),
                                mono.clone(),
                                fg,
                            );
                        }
                    }
                }
            }

            let nav_y = screen.top() + ((rows - 1) as f32 * row_height);

            if is_grid_page {
                // The index page carries its own fastext bar (row 24).
            } else if self.pages.len() > 1 {
                let idx = self.current_index + 1;
                let nav_text = format!("{}/{}", idx, self.pages.len());
                let nav_bg_rect = egui::Rect::from_min_size(
                    egui::pos2(cl + 1.0, nav_y),
                    egui::vec2(cell_w * 5.0, row_height),
                );
                draw_rect(&painter, nav_bg_rect, green);
                painter.text(
                    egui::pos2(cl + 2.0, nav_y + text_y_offset),
                    egui::Align2::LEFT_TOP,
                    &nav_text,
                    mono.clone(),
                    black,
                );

                let page_num_text = format!("P{:03}", page.page_number);
                let page_bg_rect = egui::Rect::from_min_size(
                    egui::pos2(cl + cell_w * 6.0, nav_y),
                    egui::vec2(cell_w * 5.0, row_height),
                );
                draw_rect(&painter, page_bg_rect, green);
                painter.text(
                    egui::pos2(cl + cell_w * 6.0 + 2.0, nav_y + text_y_offset),
                    egui::Align2::LEFT_TOP,
                    &page_num_text,
                    mono.clone(),
                    black,
                );

                let cycle_hint = "\u{2190} \u{2192} Cycle";
                painter.text(
                    egui::pos2(cl + cell_w * 12.0, nav_y + text_y_offset),
                    egui::Align2::LEFT_TOP,
                    cycle_hint,
                    mono.clone(),
                    white,
                );
            } else {
                let links = [
                    ("Index", 0),
                    ("Subtitles", 12),
                    ("F1 Help", 24),
                ];
                for (label, col) in &links {
                    let lx = cl + (*col as f32 * cell_w);
                    let bg_rect = egui::Rect::from_min_size(
                        egui::pos2(lx, nav_y),
                        egui::vec2(cell_w * 9.0, row_height),
                    );
                    draw_rect(&painter, bg_rect, green);
                    painter.text(
                        egui::pos2(lx + 2.0, nav_y + text_y_offset),
                        egui::Align2::LEFT_TOP,
                        label,
                        mono.clone(),
                        black,
                    );
                }
            }

            self.effects.apply(
                &painter,
                screen,
                &mut self.rolling_scanline_y,
                self.frame_count,
            );

            self.frame_count = self.frame_count.wrapping_add(1);
        });
    }
}
