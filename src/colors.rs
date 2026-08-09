#![allow(dead_code)]

pub type ColorRgb = [u8; 3];

pub const BLACK: ColorRgb = [0, 0, 0];
pub const RED: ColorRgb = [255, 0, 0];
pub const GREEN: ColorRgb = [0, 255, 0];
pub const YELLOW: ColorRgb = [255, 255, 0];
pub const BLUE: ColorRgb = [0, 0, 255];
pub const MAGENTA: ColorRgb = [255, 0, 255];
pub const CYAN: ColorRgb = [0, 255, 255];
pub const WHITE: ColorRgb = [255, 255, 255];

pub fn to_color32(c: ColorRgb) -> egui::Color32 {
    egui::Color32::from_rgb(c[0], c[1], c[2])
}

pub fn to_color32_alpha(c: ColorRgb, a: u8) -> egui::Color32 {
    egui::Color32::from_rgba_premultiplied(c[0], c[1], c[2], a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_to_color32() {
        let c = to_color32(BLACK);
        assert_eq!(c.r(), 0);
        assert_eq!(c.g(), 0);
        assert_eq!(c.b(), 0);
        assert_eq!(c.a(), 255);
    }

    #[test]
    fn white_to_color32() {
        let c = to_color32(WHITE);
        assert_eq!(c.r(), 255);
        assert_eq!(c.g(), 255);
        assert_eq!(c.b(), 255);
        assert_eq!(c.a(), 255);
    }

    #[test]
    fn cyan_to_color32() {
        let c = to_color32(CYAN);
        assert_eq!(c.r(), 0);
        assert_eq!(c.g(), 255);
        assert_eq!(c.b(), 255);
    }

    #[test]
    fn red_with_alpha() {
        let c = to_color32_alpha(RED, 128);
        assert_eq!(c.r(), 255);
        assert_eq!(c.g(), 0);
        assert_eq!(c.b(), 0);
        assert_eq!(c.a(), 128);
    }

    #[test]
    fn black_with_zero_alpha() {
        let c = to_color32_alpha(BLACK, 0);
        assert_eq!(c.a(), 0);
    }

    #[test]
    fn all_colors_are_distinct() {
        let colors = [BLACK, RED, GREEN, YELLOW, BLUE, MAGENTA, CYAN, WHITE];
        for i in 0..colors.len() {
            for j in (i + 1)..colors.len() {
                let ci = to_color32(colors[i]);
                let cj = to_color32(colors[j]);
                assert_ne!(ci, cj, "Color {:?} equals {:?}", colors[i], colors[j]);
            }
        }
    }
}
