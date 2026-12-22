use serde::{Deserialize, Serialize};

pub type ColorRgb = [u8; 3];

pub const BLACK: ColorRgb = [0, 0, 0];
pub const RED: ColorRgb = [255, 0, 0];
pub const GREEN: ColorRgb = [0, 255, 0];
pub const YELLOW: ColorRgb = [255, 255, 0];
pub const BLUE: ColorRgb = [0, 0, 255];
pub const MAGENTA: ColorRgb = [255, 0, 255];
pub const CYAN: ColorRgb = [0, 255, 255];
pub const WHITE: ColorRgb = [255, 255, 255];

/// The fixed eight-colour Level 1 Teletext palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TeletextColor {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    #[default]
    White,
}

impl TeletextColor {
    pub const ALL: [Self; 8] = [
        Self::Black,
        Self::Red,
        Self::Green,
        Self::Yellow,
        Self::Blue,
        Self::Magenta,
        Self::Cyan,
        Self::White,
    ];

    pub const fn to_rgb(self) -> ColorRgb {
        match self {
            Self::Black => BLACK,
            Self::Red => RED,
            Self::Green => GREEN,
            Self::Yellow => YELLOW,
            Self::Blue => BLUE,
            Self::Magenta => MAGENTA,
            Self::Cyan => CYAN,
            Self::White => WHITE,
        }
    }

    /// CSS-style `#RRGGBB` string, used by OpenTUI and other adapters.
    pub fn to_hex(self) -> String {
        let [r, g, b] = self.to_rgb();
        format!("#{r:02X}{g:02X}{b:02X}")
    }

    /// Standard ANSI SGR foreground code (30-37).
    pub const fn ansi_fg(self) -> u8 {
        match self {
            Self::Black => 30,
            Self::Red => 31,
            Self::Green => 32,
            Self::Yellow => 33,
            Self::Blue => 34,
            Self::Magenta => 35,
            Self::Cyan => 36,
            Self::White => 37,
        }
    }

    /// Standard ANSI SGR background code (40-47).
    pub const fn ansi_bg(self) -> u8 {
        self.ansi_fg() + 10
    }

    pub const fn palette_index(self) -> usize {
        match self {
            Self::Black => 0,
            Self::Red => 1,
            Self::Green => 2,
            Self::Yellow => 3,
            Self::Blue => 4,
            Self::Magenta => 5,
            Self::Cyan => 6,
            Self::White => 7,
        }
    }

    pub const fn from_palette_index(index: usize) -> Self {
        Self::ALL[index % 8]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "black" => Some(Self::Black),
            "red" => Some(Self::Red),
            "green" => Some(Self::Green),
            "yellow" => Some(Self::Yellow),
            "blue" => Some(Self::Blue),
            "magenta" => Some(Self::Magenta),
            "cyan" => Some(Self::Cyan),
            "white" => Some(Self::White),
            _ => None,
        }
    }
}

impl std::fmt::Display for TeletextColor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::Black => "black",
            Self::Red => "red",
            Self::Green => "green",
            Self::Yellow => "yellow",
            Self::Blue => "blue",
            Self::Magenta => "magenta",
            Self::Cyan => "cyan",
            Self::White => "white",
        };
        f.write_str(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_has_eight_distinct_colours() {
        let mut rgbs = Vec::new();
        for color in TeletextColor::ALL {
            let rgb = color.to_rgb();
            assert!(!rgbs.contains(&rgb), "duplicate colour for {color}");
            rgbs.push(rgb);
        }
        assert_eq!(rgbs.len(), 8);
    }

    #[test]
    fn rgb_values_match_classic_palette() {
        assert_eq!(TeletextColor::Black.to_rgb(), BLACK);
        assert_eq!(TeletextColor::Red.to_rgb(), RED);
        assert_eq!(TeletextColor::Green.to_rgb(), GREEN);
        assert_eq!(TeletextColor::Yellow.to_rgb(), YELLOW);
        assert_eq!(TeletextColor::Blue.to_rgb(), BLUE);
        assert_eq!(TeletextColor::Magenta.to_rgb(), MAGENTA);
        assert_eq!(TeletextColor::Cyan.to_rgb(), CYAN);
        assert_eq!(TeletextColor::White.to_rgb(), WHITE);
    }

    #[test]
    fn hex_and_ansi_mappings_are_consistent() {
        assert_eq!(TeletextColor::Red.to_hex(), "#FF0000");
        assert_eq!(TeletextColor::Cyan.to_hex(), "#00FFFF");
        assert_eq!(TeletextColor::Red.ansi_fg(), 31);
        assert_eq!(TeletextColor::Red.ansi_bg(), 41);
        assert_eq!(TeletextColor::White.ansi_fg(), 37);
        assert_eq!(TeletextColor::White.ansi_bg(), 47);
    }

    #[test]
    fn from_name_round_trips_all_colours() {
        for color in TeletextColor::ALL {
            assert_eq!(TeletextColor::from_name(&color.to_string()), Some(color));
        }
        assert_eq!(TeletextColor::from_name("nope"), None);
    }

    #[test]
    fn palette_index_round_trips() {
        for index in 0..8 {
            let color = TeletextColor::from_palette_index(index);
            assert_eq!(color.palette_index(), index);
        }
    }
}
