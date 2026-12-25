use crate::color::TeletextColor;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const CURRENT_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_INDEX_PAGE: u16 = 100;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read or write config: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to parse or serialise config: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct EffectSettings {
    pub enable_static: bool,
    pub enable_scanlines: bool,
    pub enable_banding_flicker: bool,
    pub enable_rolling_scanline: bool,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SectionConfig {
    pub id: String,
    pub label: String,
    pub page: u16,
    pub feed_url: String,
    pub enabled: bool,
    pub color: TeletextColor,
    pub max_items: usize,
    pub refresh_interval_minutes: u32,
}

impl Default for SectionConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: "News".to_owned(),
            page: 200,
            feed_url: String::new(),
            enabled: true,
            color: TeletextColor::Yellow,
            max_items: 10,
            refresh_interval_minutes: 15,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct RotationSettings {
    /// Page number of the front/index page.
    pub index_page: u16,
    /// Whether the index page is part of the page rotation.
    pub include_index: bool,
    /// Seconds each page is held before advancing.
    pub page_dwell_seconds: u32,
}

impl Default for RotationSettings {
    fn default() -> Self {
        Self {
            index_page: DEFAULT_INDEX_PAGE,
            include_index: true,
            page_dwell_seconds: 10,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct BroadcastSettings {
    /// Output frame width in pixels, including the default one-cell black
    /// border. Default 1260x972 is 42x27 cells at 30x36 px: the active 40x25
    /// Telefact grid (1200x900, exact 4:3) inside a one-cell black border.
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub music_dir: String,
    pub shuffle_music: bool,
    pub loop_music: bool,
    pub ffmpeg_path: String,
    pub video_bitrate: String,
    pub audio_bitrate: String,
    /// Environment variable holding the RTMP ingest URL (no secrets in config).
    pub rtmp_url_env: String,
    /// Environment variable holding the YouTube stream key.
    pub stream_key_env: String,
    /// Optional local recording path; empty disables recording.
    pub record_file: String,
}

impl Default for BroadcastSettings {
    fn default() -> Self {
        Self {
            width: 1260,
            height: 972,
            fps: 25,
            music_dir: "Assets/Music".to_owned(),
            shuffle_music: true,
            loop_music: true,
            ffmpeg_path: "ffmpeg".to_owned(),
            video_bitrate: "2500k".to_owned(),
            audio_bitrate: "128k".to_owned(),
            rtmp_url_env: "TELEFACT_RTMP_URL".to_owned(),
            stream_key_env: "TELEFACT_STREAM_KEY".to_owned(),
            record_file: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ConfigSettings {
    pub schema_version: u32,
    pub cell_width: u32,
    pub cell_height: u32,
    pub enable_music: bool,
    /// Legacy flat feed list; kept in sync for the existing egui app during migration.
    pub rss_feeds: Vec<String>,
    /// Legacy page start; kept in sync for the existing egui app during migration.
    pub rss_page_start: u16,
    pub effects: EffectSettings,
    pub sections: Vec<SectionConfig>,
    pub rotation: RotationSettings,
    pub broadcast: BroadcastSettings,
}

impl Default for ConfigSettings {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            cell_width: 20,
            cell_height: 26,
            enable_music: false,
            rss_feeds: Vec::new(),
            rss_page_start: DEFAULT_INDEX_PAGE,
            effects: EffectSettings::default(),
            sections: Vec::new(),
            rotation: RotationSettings::default(),
            broadcast: BroadcastSettings::default(),
        }
    }
}

impl ConfigSettings {
    pub fn from_json_str(json: &str) -> Result<Self, ConfigError> {
        let mut config: ConfigSettings = serde_json::from_str(json)?;
        config.migrate();
        Ok(config)
    }

    pub fn to_json_string(&self) -> Result<String, ConfigError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        let data = std::fs::read_to_string(path)?;
        Self::from_json_str(&data)
    }

    /// Search the working directory and its parents for `config.json`.
    pub fn find_config_file() -> Option<PathBuf> {
        let candidates = [
            PathBuf::from("config.json"),
            PathBuf::from("../config.json"),
            PathBuf::from("../../config.json"),
        ];
        candidates.into_iter().find(|path| path.exists())
    }

    pub fn load() -> Self {
        if let Some(path) = Self::find_config_file() {
            match Self::load_from(&path) {
                Ok(config) => {
                    println!("[ConfigManager] Loaded config from {}", path.display());
                    return config;
                }
                Err(e) => {
                    eprintln!("[ConfigManager] Failed to load {}: {e}", path.display());
                }
            }
        }
        println!("[ConfigManager] config.json not found, using defaults");
        Self::default()
    }

    /// Upgrade legacy config fields into the section/rotation model.
    pub fn migrate(&mut self) {
        if self.rotation.index_page == 0 {
            self.rotation.index_page = DEFAULT_INDEX_PAGE;
        }
        if self.rotation.page_dwell_seconds == 0 {
            self.rotation.page_dwell_seconds = RotationSettings::default().page_dwell_seconds;
        }

        if self.sections.is_empty() && !self.rss_feeds.is_empty() {
            let base = self.rss_page_start.max(100);
            let colors = [
                TeletextColor::Yellow,
                TeletextColor::Cyan,
                TeletextColor::Green,
                TeletextColor::Magenta,
            ];
            for (i, url) in self.rss_feeds.iter().enumerate() {
                let Some(page) = (i + 1)
                    .checked_mul(100)
                    .and_then(|offset| u16::try_from(offset).ok())
                    .and_then(|offset| base.checked_add(offset))
                else {
                    break;
                };
                // Leave room for the story pages (default max_items 10).
                if page.saturating_add(9) > 899 {
                    break;
                }
                self.sections.push(SectionConfig {
                    id: format!("section-{}", i + 1),
                    label: format!("News {}", i + 1),
                    page,
                    feed_url: url.clone(),
                    enabled: true,
                    color: colors[i % colors.len()],
                    max_items: 10,
                    refresh_interval_minutes: 15,
                });
            }
        }

        self.schema_version = CURRENT_SCHEMA_VERSION;
    }

    /// Keep legacy flat fields aligned with sections for the current egui app.
    pub fn sync_legacy_fields(&mut self) {
        self.rss_feeds = self
            .sections
            .iter()
            .filter(|section| section.enabled)
            .map(|section| section.feed_url.clone())
            .collect();
        self.rss_page_start = self.rotation.index_page;
    }

    /// Atomically write the config to `path`.
    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        let json = self.to_json_string()?;
        let parent = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "config.json".to_owned());
        let tmp_path = parent.join(format!(".{file_name}.{}.tmp", std::process::id()));
        std::fs::write(&tmp_path, json)?;
        if let Err(err) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "telefact-{name}-{}-{nanos}.json",
            std::process::id()
        ))
    }

    #[test]
    fn default_config_values() {
        let config = ConfigSettings::default();
        assert_eq!(config.cell_width, 20);
        assert_eq!(config.cell_height, 26);
        assert!(!config.enable_music);
        assert!(config.rss_feeds.is_empty());
        assert_eq!(config.rss_page_start, 100);
        assert_eq!(config.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(config.rotation.index_page, 100);
        assert_eq!(config.rotation.page_dwell_seconds, 10);
        assert!(config.sections.is_empty());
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
        let config: ConfigSettings = ConfigSettings::from_json_str(json).unwrap();
        assert_eq!(config.cell_width, 30);
        assert_eq!(config.cell_height, 26);
        assert!(!config.enable_music);
        assert!(config.effects.enable_static);
        assert!(config.sections.is_empty());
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
        let config = ConfigSettings::from_json_str(json).unwrap();
        assert_eq!(config.cell_width, 16);
        assert_eq!(config.cell_height, 22);
        assert!(config.enable_music);
        assert_eq!(config.rss_feeds.len(), 1);
        assert_eq!(config.rss_page_start, 200);
        assert!(!config.effects.enable_static);
        assert!(!config.effects.enable_scanlines);
        assert!(!config.effects.enable_banding_flicker);
        assert!(!config.effects.enable_rolling_scanline);
        assert_eq!(config.sections.len(), 1);
        assert_eq!(config.sections[0].page, 300);
    }

    #[test]
    fn parse_empty_json() {
        let config = ConfigSettings::from_json_str("{}").unwrap();
        assert_eq!(config.cell_width, 20);
        assert_eq!(config.cell_height, 26);
    }

    #[test]
    fn migrates_legacy_generic_feeds_into_sections() {
        let json = r#"{
            "rss_feeds": [
                "https://feeds.bbci.co.uk/news/rss.xml",
                "https://rss.nytimes.com/services/xml/rss/nyt/Technology.xml",
                "https://www.theguardian.com/technology/rss"
            ],
            "rss_page_start": 100
        }"#;
        let config = ConfigSettings::from_json_str(json).unwrap();
        assert_eq!(config.sections.len(), 3);
        assert_eq!(config.sections[0].page, 200);
        assert_eq!(config.sections[1].page, 300);
        assert_eq!(config.sections[2].page, 400);
        assert_eq!(config.sections[0].color, TeletextColor::Yellow);
        assert_eq!(config.sections[1].color, TeletextColor::Cyan);
        assert_eq!(config.sections[2].color, TeletextColor::Green);
        assert!(config.sections.iter().all(|s| s.enabled));
        assert!(config.sections.iter().all(|s| s.max_items == 10));
    }

    #[test]
    fn existing_sections_are_not_remigrated() {
        let json = r#"{
            "rss_feeds": ["https://legacy.example/rss"],
            "sections": [
                {
                    "id": "custom",
                    "label": "Custom",
                    "page": 500,
                    "feed_url": "https://example.com/rss",
                    "enabled": true,
                    "color": "red",
                    "max_items": 5,
                    "refresh_interval_minutes": 30
                }
            ]
        }"#;
        let config = ConfigSettings::from_json_str(json).unwrap();
        assert_eq!(config.sections.len(), 1);
        assert_eq!(config.sections[0].id, "custom");
        assert_eq!(config.sections[0].color, TeletextColor::Red);
    }

    #[test]
    fn save_and_load_round_trip() {
        let mut config = ConfigSettings::default();
        config.migrate();
        let json = config.to_json_string().unwrap();
        let parsed = ConfigSettings::from_json_str(&json).unwrap();
        assert_eq!(parsed, config);
    }

    #[test]
    fn save_to_writes_file_and_cleans_up_temp() {
        let path = temp_path("config-save");
        let mut config = ConfigSettings::default();
        config.broadcast.width = 1280;
        config.save_to(&path).unwrap();
        let loaded = ConfigSettings::load_from(&path).unwrap();
        assert_eq!(loaded.broadcast.width, 1280);
        let tmp_prefix = format!(".{}.", path.file_name().unwrap().to_string_lossy());
        let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.starts_with(&tmp_prefix) && name.ends_with(".tmp")
            })
            .collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn save_to_overwrites_existing_file() {
        let path = temp_path("config-overwrite");
        let mut config = ConfigSettings::default();
        config.broadcast.width = 1200;
        config.save_to(&path).unwrap();
        config.broadcast.width = 1920;
        config.broadcast.height = 1080;
        config.enable_music = true;
        config.save_to(&path).unwrap();
        let loaded = ConfigSettings::load_from(&path).unwrap();
        assert_eq!(loaded.broadcast.width, 1920);
        assert_eq!(loaded.broadcast.height, 1080);
        assert!(loaded.enable_music);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn default_broadcast_geometry_includes_one_cell_border() {
        let broadcast = BroadcastSettings::default();
        assert_eq!(broadcast.width, 1260);
        assert_eq!(broadcast.height, 972);
        assert_eq!(broadcast.fps, 25);
        // Active 40x25 grid at 30x36 px remains exact 4:3 inside the border.
        assert_eq!((1260 - 2 * 30) * 3, (972 - 2 * 36) * 4);
    }
}
