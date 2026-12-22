/// A packed RGBA8 video frame produced by the renderer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Frame {
    pub fn new(width: u32, height: u32, fill: [u8; 4]) -> Self {
        let len = width as usize * height as usize * 4;
        let mut pixels = Vec::with_capacity(len);
        for _ in 0..(width as usize * height as usize) {
            pixels.extend_from_slice(&fill);
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        &mut self.pixels
    }

    pub fn into_pixels(self) -> Vec<u8> {
        self.pixels
    }

    pub fn stride(&self) -> usize {
        self.width as usize * 4
    }

    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let idx = (y as usize * self.width as usize + x as usize) * 4;
        Some([
            self.pixels[idx],
            self.pixels[idx + 1],
            self.pixels[idx + 2],
            self.pixels[idx + 3],
        ])
    }

    pub fn set_pixel(&mut self, x: i32, y: i32, rgba: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let idx = (y as usize * self.width as usize + x as usize) * 4;
        self.pixels[idx..idx + 4].copy_from_slice(&rgba);
    }

    /// Fill an axis-aligned rectangle, clipping against the frame bounds.
    pub fn fill_rect(&mut self, x: i32, y: i32, width: i32, height: i32, rgba: [u8; 4]) {
        if width <= 0 || height <= 0 {
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x as i64 + width as i64).min(self.width as i64);
        let y1 = (y as i64 + height as i64).min(self.height as i64);
        if x0 as i64 >= x1 || y0 as i64 >= y1 {
            return;
        }
        let row_len = (x1 - x0 as i64) as usize * 4;
        let start_col = x0 as usize * 4;
        for row in y0 as i64..y1 {
            let idx = row as usize * self.stride() + start_col;
            for chunk in self.pixels[idx..idx + row_len].chunks_exact_mut(4) {
                chunk.copy_from_slice(&rgba);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_and_reads_pixels() {
        let mut frame = Frame::new(4, 3, [0, 0, 0, 255]);
        assert_eq!(frame.width(), 4);
        assert_eq!(frame.height(), 3);
        assert_eq!(frame.pixels().len(), 4 * 3 * 4);
        assert_eq!(frame.pixel(0, 0), Some([0, 0, 0, 255]));
        frame.fill_rect(1, 1, 2, 2, [255, 0, 0, 255]);
        assert_eq!(frame.pixel(1, 1), Some([255, 0, 0, 255]));
        assert_eq!(frame.pixel(2, 2), Some([255, 0, 0, 255]));
        assert_eq!(frame.pixel(0, 0), Some([0, 0, 0, 255]));
        assert_eq!(frame.pixel(3, 2), Some([0, 0, 0, 255]));
    }

    #[test]
    fn clipping_handles_out_of_bounds_rects() {
        let mut frame = Frame::new(3, 3, [0, 0, 0, 255]);
        frame.fill_rect(-2, -2, 3, 3, [1, 2, 3, 255]);
        assert_eq!(frame.pixel(0, 0), Some([1, 2, 3, 255]));
        assert_eq!(frame.pixel(1, 0), Some([0, 0, 0, 255]));
        frame.fill_rect(2, 2, 10, 10, [9, 9, 9, 255]);
        assert_eq!(frame.pixel(2, 2), Some([9, 9, 9, 255]));
        frame.set_pixel(5, 5, [1, 1, 1, 255]);
        frame.set_pixel(-1, 0, [1, 1, 1, 255]);
        assert_eq!(frame.pixel(0, 0), Some([1, 2, 3, 255]));
    }
}
