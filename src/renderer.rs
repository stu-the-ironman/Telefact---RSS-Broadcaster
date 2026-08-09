#![allow(dead_code)]

use crate::config::ConfigSettings;

pub const GRID_COLS: u32 = 40;
pub const GRID_ROWS: u32 = 24;

pub struct Renderer {
    pub cell_width: u32,
    pub cell_height: u32,
    pub top_margin: f32,
    pub font_size: f32,
}

impl Renderer {
    pub fn new(config: &ConfigSettings) -> Self {
        Self {
            cell_width: config.cell_width,
            cell_height: config.cell_height,
            top_margin: 18.0,
            font_size: 20.0,
        }
    }
}
