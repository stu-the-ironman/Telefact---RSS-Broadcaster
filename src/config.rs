use serde::Deserialize;

const DEFAULT_CELL_WIDTH: u32 = 20;
const DEFAULT_CELL_HEIGHT: u32 = 26;

#[derive(Debug, Deserialize)]
pub struct ConfigSettings {
    #[serde(default = "default_cell_width")]
    pub cell_width: u32,

    #[serde(default = "default_cell_height")]
    pub cell_height: u32,

    #[serde(default)]
    #[allow(dead_code)]
    pub enable_music: bool,

    #[cfg_attr(not(feature = "rss"), allow(dead_code))]
    #[serde(default)]
    pub rss_feeds: Vec<String>,

    #[cfg_attr(not(feature = "rss"), allow(dead_code))]
    #[serde(default = "default_rss_page_start")]
    pub rss_page_start: u16,

    #[serde(default)]
    pub effects: EffectSettings,
}

#[derive(Debug, Deserialize)]
pub struct EffectSettings {
    #[serde(default = "default_true")]
    pub enable_static: bool,

    #[serde(default = "default_true")]
    pub enable_scanlines: bool,

    #[serde(default = "default_true")]
    pub enable_banding_flicker: bool,

    #[serde(default = "default_true")]
    pub enable_rolling_scanline: bool,
}

fn default_cell_width() -> u32 {
    DEFAULT_CELL_WIDTH
}
fn default_cell_height() -> u32 {
    DEFAULT_CELL_HEIGHT
}
fn default_true() -> bool {
    true
}
fn default_rss_page_start() -> u16 {
    100
}

impl Default for EffectSettings {
    fn default() -> Self {
        Self {
            enable_static: true,
            enable_scanlines: true,
            enable_banding_flicker: true,
            enable_rolling_scanline: true,
        }
    }
}

impl Default for ConfigSettings {
    fn default() -> Self {
        Self {
            cell_width: DEFAULT_CELL_WIDTH,
            cell_height: DEFAULT_CELL_HEIGHT,
            enable_music: false,
            rss_feeds: vec![],
            rss_page_start: 100,
            effects: EffectSettings::default(),
        }
    }
}

impl ConfigSettings {
    pub fn load() -> Self {
        let candidates = [
            std::path::PathBuf::from("config.json"),
            std::path::PathBuf::from("../config.json"),
            std::path::PathBuf::from("../../config.json"),
        ];

        for path in &candidates {
            if path.exists() {
                match std::fs::read_to_string(path) {
                    Ok(data) => match serde_json::from_str(&data) {
                        Ok(config) => {
                            println!(
                                "[ConfigManager] Loaded config from {}",
                                path.display()
                            );
                            return config;
                        }
                        Err(e) => {
                            eprintln!(
                                "[ConfigManager] Failed to parse {}: {e}",
                                path.display()
                            );
                        }
                    },
                    Err(e) => {
                        eprintln!(
                            "[ConfigManager] Failed to read {}: {e}",
                            path.display()
                        );
                    }
                }
            }
        }

        println!("[ConfigManager] config.json not found, using defaults");
        Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_values() {
        let config = ConfigSettings::default();
        assert_eq!(config.cell_width, 20);
        assert_eq!(config.cell_height, 26);
        assert!(!config.enable_music);
        assert!(config.rss_feeds.is_empty());
        assert_eq!(config.rss_page_start, 100);
    }

    #[test]
    fn default_effects_all_enabled() {
        let effects = EffectSettings::default();
        assert!(effects.enable_static);
        assert!(effects.enable_scanlines);
        assert!(effects.enable_banding_flicker);
        assert!(effects.enable_rolling_scanline);
    }

    #[test]
    fn parse_partial_json() {
        let json = r#"{"cell_width": 30}"#;
        let config: ConfigSettings = serde_json::from_str(json).unwrap();
        assert_eq!(config.cell_width, 30);
        assert_eq!(config.cell_height, 26);
        assert!(!config.enable_music);
        assert!(config.effects.enable_static);
    }

    #[test]
    fn parse_full_json() {
        let json = r#"{
            "cell_width": 16,
            "cell_height": 22,
            "enable_music": true,
            "rss_feeds": ["https://example.com/rss"],
            "rss_page_start": 200,
            "effects": {
                "enable_static": false,
                "enable_scanlines": false,
                "enable_banding_flicker": false,
                "enable_rolling_scanline": false
            }
        }"#;
        let config: ConfigSettings = serde_json::from_str(json).unwrap();
        assert_eq!(config.cell_width, 16);
        assert_eq!(config.cell_height, 22);
        assert!(config.enable_music);
        assert_eq!(config.rss_feeds.len(), 1);
        assert_eq!(config.rss_page_start, 200);
        assert!(!config.effects.enable_static);
        assert!(!config.effects.enable_scanlines);
        assert!(!config.effects.enable_banding_flicker);
        assert!(!config.effects.enable_rolling_scanline);
    }

    #[test]
    fn parse_empty_json() {
        let json = "{}";
        let config: ConfigSettings = serde_json::from_str(json).unwrap();
        assert_eq!(config.cell_width, 20);
        assert_eq!(config.cell_height, 26);
    }
}
