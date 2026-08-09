#![allow(dead_code)]

use crate::config::EffectSettings;

pub struct Effects {
    pub enable_static: bool,
    pub enable_scanlines: bool,
    pub enable_banding_flicker: bool,
    pub enable_rolling_scanline: bool,
    cols: u32,
    rows: u32,
    cell_width: u32,
    cell_height: u32,
}

impl Effects {
    pub fn new(
        settings: &EffectSettings,
        cols: u32,
        rows: u32,
        cell_width: u32,
        cell_height: u32,
    ) -> Self {
        Self {
            enable_static: settings.enable_static,
            enable_scanlines: settings.enable_scanlines,
            enable_banding_flicker: settings.enable_banding_flicker,
            enable_rolling_scanline: settings.enable_rolling_scanline,
            cols,
            rows,
            cell_width,
            cell_height,
        }
    }

    pub fn apply(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        rolling_scanline_y: &mut i32,
        frame_count: u32,
    ) {
        if self.enable_static {
            self.apply_static(painter, rect, frame_count);
        }
        if self.enable_scanlines {
            self.apply_scanlines(painter, rect);
        }
        if self.enable_banding_flicker {
            self.apply_banding_flicker(painter, rect, frame_count);
        }
        if self.enable_rolling_scanline {
            self.apply_rolling_scanline(painter, rect, rolling_scanline_y);
        }
    }

    fn apply_static(&self, painter: &egui::Painter, rect: egui::Rect, _frame_count: u32) {
        let overlay = egui::Rect::from_min_size(rect.min, rect.size());
        let color = egui::Color32::from_rgba_premultiplied(2, 2, 2, 2);
        painter.rect_filled(overlay, 0.0, color);
    }

    fn apply_scanlines(&self, painter: &egui::Painter, rect: egui::Rect) {
        let step = 2;
        let mut y = rect.top() as i32;
        let bottom = rect.bottom() as i32;
        let color = egui::Color32::from_rgba_premultiplied(0, 0, 0, 60);

        while y < bottom {
            let line_rect = egui::Rect::from_min_size(
                egui::pos2(rect.left(), y as f32),
                egui::vec2(rect.width(), 1.0),
            );
            painter.rect_filled(line_rect, 0.0, color);
            y += step;
        }
    }

    fn apply_banding_flicker(&self, painter: &egui::Painter, rect: egui::Rect, frame_count: u32) {
        if frame_count.is_multiple_of(2) {
            let half_height = rect.height() / 2.0;
            let flicker_rect = egui::Rect::from_min_size(
                rect.min,
                egui::vec2(rect.width(), half_height),
            );
            let color = egui::Color32::from_rgba_premultiplied(0, 0, 0, 5);
            painter.rect_filled(flicker_rect, 0.0, color);
        }
    }

    fn apply_rolling_scanline(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        rolling_scanline_y: &mut i32,
    ) {
        let bar_height = 2.0;
        let color = egui::Color32::from_rgba_premultiplied(10, 10, 10, 10);

        let bar_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left(), *rolling_scanline_y as f32),
            egui::vec2(rect.width(), bar_height),
        );
        painter.rect_filled(bar_rect, 0.0, color);

        *rolling_scanline_y += 2;
        let bottom = rect.bottom() as i32;
        if *rolling_scanline_y >= bottom {
            *rolling_scanline_y = rect.top() as i32;
        }
    }
}
