use crate::color::TeletextColor;
use crate::config::{ConfigError, ConfigSettings, RotationSettings, SectionConfig};
use crate::page::{is_valid_page_number, MAX_PAGE_NUMBER, MIN_PAGE_NUMBER};
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const MAX_SECTION_LABEL_LEN: usize = 40;
pub const MAX_SECTION_ITEMS: usize = 50;
pub const MAX_REFRESH_MINUTES: u32 = 1440;

#[derive(Debug, Error)]
pub enum AdminError {
    #[error("section '{0}' not found")]
    SectionNotFound(String),
    #[error("section id '{0}' already exists")]
    DuplicateId(String),
    #[error("section label must not be empty")]
    EmptyLabel,
    #[error("section label must be at most {MAX_SECTION_LABEL_LEN} characters")]
    LabelTooLong,
    #[error("page {0} is outside the Teletext range {MIN_PAGE_NUMBER}-{MAX_PAGE_NUMBER}")]
    InvalidPage(u16),
    #[error("section page range {start}-{end} is outside {MIN_PAGE_NUMBER}-{MAX_PAGE_NUMBER}")]
    InvalidPageRange { start: u16, end: u16 },
    #[error("feed URL must start with http:// or https:// and contain no whitespace")]
    InvalidFeedUrl,
    #[error("max_items must be between 1 and {MAX_SECTION_ITEMS}, got {0}")]
    InvalidMaxItems(usize),
    #[error("refresh interval must be between 1 and {MAX_REFRESH_MINUTES} minutes, got {0}")]
    InvalidRefreshInterval(u32),
    #[error("section page range {start}-{end} overlaps '{other}'")]
    PageOverlap { start: u16, end: u16, other: String },
    #[error("section page range {start}-{end} overlaps the index page {index_page}")]
    IndexPageOverlap {
        start: u16,
        end: u16,
        index_page: u16,
    },
    #[error("rotation page dwell must be at least 1 second")]
    InvalidDwell,
    #[error("section order must contain each existing section exactly once")]
    InvalidOrder,
    #[error("no config path configured for saving")]
    NoConfigPath,
    #[error(transparent)]
    Config(#[from] ConfigError),
}

#[derive(Debug, Clone)]
pub struct NewSection {
    pub id: Option<String>,
    pub label: String,
    pub page: u16,
    pub feed_url: String,
    pub enabled: bool,
    pub color: TeletextColor,
    pub max_items: usize,
    pub refresh_interval_minutes: u32,
}

impl NewSection {
    pub fn new(label: &str, page: u16, feed_url: &str) -> Self {
        Self {
            id: None,
            label: label.to_owned(),
            page,
            feed_url: feed_url.to_owned(),
            enabled: true,
            color: TeletextColor::Yellow,
            max_items: 10,
            refresh_interval_minutes: 15,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SectionUpdate {
    pub label: Option<String>,
    pub page: Option<u16>,
    pub feed_url: Option<String>,
    pub enabled: Option<bool>,
    pub color: Option<TeletextColor>,
    pub max_items: Option<usize>,
    pub refresh_interval_minutes: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct AdminService {
    config: ConfigSettings,
    path: Option<PathBuf>,
}

impl AdminService {
    pub fn new(mut config: ConfigSettings, path: Option<PathBuf>) -> Self {
        config.migrate();
        Self { config, path }
    }

    pub fn config(&self) -> &ConfigSettings {
        &self.config
    }

    pub fn config_mut(&mut self) -> &mut ConfigSettings {
        &mut self.config
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn add_section(&mut self, mut new: NewSection) -> Result<SectionConfig, AdminError> {
        let label = normalize_label(&new.label)?;
        let feed_url = normalize_feed_url(&new.feed_url)?;
        validate_metrics(new.page, new.max_items, new.refresh_interval_minutes)?;

        let id = match new.id.take() {
            Some(raw) => {
                let trimmed = raw.trim().to_owned();
                if trimmed.is_empty() {
                    slugify(&label)
                } else {
                    trimmed
                }
            }
            None => unique_id(&slugify(&label), &self.config.sections),
        };
        if self.config.sections.iter().any(|section| section.id == id) {
            return Err(AdminError::DuplicateId(id));
        }

        let candidate = SectionConfig {
            id,
            label,
            page: new.page,
            feed_url,
            enabled: new.enabled,
            color: new.color,
            max_items: new.max_items,
            refresh_interval_minutes: new.refresh_interval_minutes,
        };
        self.validate_candidate(&candidate, None)?;
        self.config.sections.push(candidate.clone());
        self.config.sync_legacy_fields();
        Ok(candidate)
    }

    pub fn update_section(
        &mut self,
        id: &str,
        update: SectionUpdate,
    ) -> Result<SectionConfig, AdminError> {
        let pos = self
            .position_of(id)
            .ok_or_else(|| AdminError::SectionNotFound(id.to_owned()))?;
        let mut candidate = self.config.sections[pos].clone();

        if let Some(label) = update.label {
            candidate.label = normalize_label(&label)?;
        }
        if let Some(page) = update.page {
            candidate.page = page;
        }
        if let Some(feed_url) = update.feed_url {
            candidate.feed_url = normalize_feed_url(&feed_url)?;
        }
        if let Some(enabled) = update.enabled {
            candidate.enabled = enabled;
        }
        if let Some(color) = update.color {
            candidate.color = color;
        }
        if let Some(max_items) = update.max_items {
            candidate.max_items = max_items;
        }
        if let Some(refresh) = update.refresh_interval_minutes {
            candidate.refresh_interval_minutes = refresh;
        }

        validate_metrics(
            candidate.page,
            candidate.max_items,
            candidate.refresh_interval_minutes,
        )?;
        self.validate_candidate(&candidate, Some(pos))?;
        self.config.sections[pos] = candidate.clone();
        self.config.sync_legacy_fields();
        Ok(candidate)
    }

    pub fn remove_section(&mut self, id: &str) -> Result<SectionConfig, AdminError> {
        let pos = self
            .position_of(id)
            .ok_or_else(|| AdminError::SectionNotFound(id.to_owned()))?;
        let removed = self.config.sections.remove(pos);
        self.config.sync_legacy_fields();
        Ok(removed)
    }

    pub fn set_section_enabled(
        &mut self,
        id: &str,
        enabled: bool,
    ) -> Result<SectionConfig, AdminError> {
        self.update_section(
            id,
            SectionUpdate {
                enabled: Some(enabled),
                ..SectionUpdate::default()
            },
        )
    }

    /// Move a section in the rotation order by `delta` positions.
    pub fn move_section(&mut self, id: &str, delta: isize) -> Result<(), AdminError> {
        let pos = self
            .position_of(id)
            .ok_or_else(|| AdminError::SectionNotFound(id.to_owned()))?;
        if self.config.sections.is_empty() {
            return Ok(());
        }
        let len = self.config.sections.len();
        let target = (pos as isize + delta).clamp(0, len as isize - 1) as usize;
        if target == pos {
            return Ok(());
        }
        let section = self.config.sections.remove(pos);
        self.config.sections.insert(target, section);
        self.config.sync_legacy_fields();
        Ok(())
    }

    /// Replace the rotation order with an explicit list of section ids.
    pub fn reorder_sections(&mut self, ids: &[String]) -> Result<(), AdminError> {
        if ids.len() != self.config.sections.len() {
            return Err(AdminError::InvalidOrder);
        }
        let mut seen: Vec<&str> = Vec::with_capacity(ids.len());
        for id in ids {
            if seen.contains(&id.as_str()) {
                return Err(AdminError::InvalidOrder);
            }
            seen.push(id.as_str());
        }
        let mut ordered: Vec<SectionConfig> = Vec::with_capacity(ids.len());
        for id in ids {
            let pos = self
                .config
                .sections
                .iter()
                .position(|section| &section.id == id)
                .ok_or(AdminError::InvalidOrder)?;
            ordered.push(self.config.sections[pos].clone());
        }
        self.config.sections = ordered;
        self.config.sync_legacy_fields();
        Ok(())
    }

    pub fn set_rotation(&mut self, rotation: RotationSettings) -> Result<(), AdminError> {
        if !is_valid_page_number(rotation.index_page) {
            return Err(AdminError::InvalidPage(rotation.index_page));
        }
        if rotation.page_dwell_seconds == 0 {
            return Err(AdminError::InvalidDwell);
        }
        if rotation.include_index {
            for section in &self.config.sections {
                let (start, end) = section_range(section);
                if rotation.index_page >= start && rotation.index_page <= end {
                    return Err(AdminError::IndexPageOverlap {
                        start,
                        end,
                        index_page: rotation.index_page,
                    });
                }
            }
        }
        self.config.rotation = rotation;
        self.config.sync_legacy_fields();
        Ok(())
    }

    pub fn set_page_dwell_seconds(&mut self, seconds: u32) -> Result<(), AdminError> {
        let mut rotation = self.config.rotation.clone();
        rotation.page_dwell_seconds = seconds;
        self.set_rotation(rotation)
    }

    pub fn set_include_index(&mut self, include: bool) -> Result<(), AdminError> {
        let mut rotation = self.config.rotation.clone();
        rotation.include_index = include;
        self.set_rotation(rotation)
    }

    pub fn save(&self) -> Result<(), AdminError> {
        let path = self.path.as_ref().ok_or(AdminError::NoConfigPath)?;
        self.config.save_to(path)?;
        Ok(())
    }

    fn position_of(&self, id: &str) -> Option<usize> {
        self.config
            .sections
            .iter()
            .position(|section| section.id == id)
    }

    fn validate_candidate(
        &self,
        candidate: &SectionConfig,
        skip_index: Option<usize>,
    ) -> Result<(), AdminError> {
        let (start, end) = section_range(candidate);
        if self.config.rotation.include_index
            && self.config.rotation.index_page >= start
            && self.config.rotation.index_page <= end
        {
            return Err(AdminError::IndexPageOverlap {
                start,
                end,
                index_page: self.config.rotation.index_page,
            });
        }
        for (idx, section) in self.config.sections.iter().enumerate() {
            if Some(idx) == skip_index || section.id == candidate.id {
                continue;
            }
            let (other_start, other_end) = section_range(section);
            if start <= other_end && other_start <= end {
                return Err(AdminError::PageOverlap {
                    start,
                    end,
                    other: section.id.clone(),
                });
            }
        }
        Ok(())
    }
}

fn section_range(section: &SectionConfig) -> (u16, u16) {
    let end = section
        .page
        .saturating_add(section.max_items.saturating_sub(1) as u16);
    (section.page, end)
}

fn normalize_label(raw: &str) -> Result<String, AdminError> {
    let label = raw.trim();
    if label.is_empty() {
        return Err(AdminError::EmptyLabel);
    }
    if label.chars().count() > MAX_SECTION_LABEL_LEN {
        return Err(AdminError::LabelTooLong);
    }
    Ok(label.to_owned())
}

fn normalize_feed_url(raw: &str) -> Result<String, AdminError> {
    let url = raw.trim();
    let valid_scheme = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .is_some_and(|rest| !rest.is_empty());
    if !valid_scheme || url.chars().any(char::is_whitespace) {
        return Err(AdminError::InvalidFeedUrl);
    }
    Ok(url.to_owned())
}

fn validate_metrics(page: u16, max_items: usize, refresh: u32) -> Result<(), AdminError> {
    if !is_valid_page_number(page) {
        return Err(AdminError::InvalidPage(page));
    }
    if max_items == 0 || max_items > MAX_SECTION_ITEMS {
        return Err(AdminError::InvalidMaxItems(max_items));
    }
    if refresh == 0 || refresh > MAX_REFRESH_MINUTES {
        return Err(AdminError::InvalidRefreshInterval(refresh));
    }
    let end = page.saturating_add(max_items.saturating_sub(1) as u16);
    if end > MAX_PAGE_NUMBER {
        return Err(AdminError::InvalidPageRange { start: page, end });
    }
    Ok(())
}

fn slugify(label: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "section".to_owned()
    } else {
        out
    }
}

fn unique_id(base: &str, sections: &[SectionConfig]) -> String {
    if !sections.iter().any(|section| section.id == base) {
        return base.to_owned();
    }
    let mut n = 2;
    loop {
        let candidate = format!("{base}-{n}");
        if !sections.iter().any(|section| section.id == candidate) {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service() -> AdminService {
        AdminService::new(ConfigSettings::default(), None)
    }

    #[test]
    fn add_section_assigns_unique_ids_and_syncs_legacy() {
        let mut svc = service();
        let first = svc
            .add_section(NewSection::new("BBC News", 200, "https://bbc.example/rss"))
            .unwrap();
        assert_eq!(first.id, "bbc-news");
        assert_eq!(first.label, "BBC News");
        let second = svc
            .add_section(NewSection::new("BBC News", 300, "https://bbc2.example/rss"))
            .unwrap();
        assert_eq!(second.id, "bbc-news-2");
        assert_eq!(svc.config().sections.len(), 2);
        assert_eq!(
            svc.config().rss_feeds,
            vec![
                "https://bbc.example/rss".to_owned(),
                "https://bbc2.example/rss".to_owned()
            ]
        );
    }

    #[test]
    fn add_section_rejects_invalid_fields() {
        let mut svc = service();
        assert!(matches!(
            svc.add_section(NewSection::new("", 200, "https://example.com/rss")),
            Err(AdminError::EmptyLabel)
        ));
        assert!(matches!(
            svc.add_section(NewSection::new("News", 99, "https://example.com/rss")),
            Err(AdminError::InvalidPage(99))
        ));
        assert!(matches!(
            svc.add_section(NewSection::new("News", 200, "ftp://example.com/rss")),
            Err(AdminError::InvalidFeedUrl)
        ));
        assert!(matches!(
            svc.add_section(NewSection::new("News", 200, "https://exa mple.com/rss")),
            Err(AdminError::InvalidFeedUrl)
        ));
        let mut draft = NewSection::new("News", 200, "https://example.com/rss");
        draft.max_items = 0;
        assert!(matches!(
            svc.add_section(draft),
            Err(AdminError::InvalidMaxItems(0))
        ));
        let mut draft = NewSection::new("News", 200, "https://example.com/rss");
        draft.refresh_interval_minutes = 0;
        assert!(matches!(
            svc.add_section(draft),
            Err(AdminError::InvalidRefreshInterval(0))
        ));
    }

    #[test]
    fn add_section_rejects_page_overlap_with_index_and_other_sections() {
        let mut svc = service();
        assert!(matches!(
            svc.add_section(NewSection::new(
                "Index Clash",
                95,
                "https://example.com/rss"
            )),
            Err(AdminError::InvalidPage(95))
        ));
        assert!(matches!(
            svc.add_section(NewSection::new(
                "Index Clash",
                100,
                "https://example.com/rss"
            )),
            Err(AdminError::IndexPageOverlap { .. })
        ));
        svc.add_section(NewSection::new("News", 200, "https://example.com/news"))
            .unwrap();
        assert!(matches!(
            svc.add_section(NewSection::new(
                "More News",
                205,
                "https://example.com/more"
            )),
            Err(AdminError::PageOverlap { .. })
        ));
        // Adjacent ranges are allowed.
        let mut adjacent = NewSection::new("Sport", 210, "https://example.com/sport");
        adjacent.max_items = 10;
        assert!(svc.add_section(adjacent).is_ok());
    }

    #[test]
    fn update_section_changes_feed_and_validates() {
        let mut svc = service();
        svc.add_section(NewSection::new("News", 200, "https://example.com/news"))
            .unwrap();
        let updated = svc
            .update_section(
                "news",
                SectionUpdate {
                    label: Some("World News".to_owned()),
                    feed_url: Some("https://example.com/world".to_owned()),
                    color: Some(TeletextColor::Cyan),
                    max_items: Some(5),
                    ..SectionUpdate::default()
                },
            )
            .unwrap();
        assert_eq!(updated.label, "World News");
        assert_eq!(updated.feed_url, "https://example.com/world");
        assert_eq!(updated.color, TeletextColor::Cyan);
        assert_eq!(updated.max_items, 5);
        assert_eq!(svc.config().rss_feeds, vec!["https://example.com/world"]);

        assert!(matches!(
            svc.update_section(
                "missing",
                SectionUpdate {
                    enabled: Some(false),
                    ..SectionUpdate::default()
                }
            ),
            Err(AdminError::SectionNotFound(_))
        ));
        assert!(matches!(
            svc.update_section(
                "news",
                SectionUpdate {
                    feed_url: Some("not-a-url".to_owned()),
                    ..SectionUpdate::default()
                }
            ),
            Err(AdminError::InvalidFeedUrl)
        ));
    }

    #[test]
    fn remove_section_updates_legacy_fields() {
        let mut svc = service();
        svc.add_section(NewSection::new("News", 200, "https://example.com/news"))
            .unwrap();
        svc.add_section(NewSection::new("Sport", 300, "https://example.com/sport"))
            .unwrap();
        let removed = svc.remove_section("news").unwrap();
        assert_eq!(removed.id, "news");
        assert_eq!(svc.config().sections.len(), 1);
        assert_eq!(svc.config().rss_feeds, vec!["https://example.com/sport"]);
        assert!(matches!(
            svc.remove_section("news"),
            Err(AdminError::SectionNotFound(_))
        ));
    }

    #[test]
    fn move_and_reorder_sections_control_rotation_order() {
        let mut svc = service();
        svc.add_section(NewSection::new("News", 200, "https://example.com/news"))
            .unwrap();
        svc.add_section(NewSection::new("Sport", 300, "https://example.com/sport"))
            .unwrap();
        svc.add_section(NewSection::new(
            "Weather",
            400,
            "https://example.com/weather",
        ))
        .unwrap();

        svc.move_section("weather", -1).unwrap();
        let ids: Vec<&str> = svc
            .config()
            .sections
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, vec!["news", "weather", "sport"]);

        svc.reorder_sections(&["sport".to_owned(), "news".to_owned(), "weather".to_owned()])
            .unwrap();
        let ids: Vec<&str> = svc
            .config()
            .sections
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, vec!["sport", "news", "weather"]);

        assert!(matches!(
            svc.reorder_sections(&["sport".to_owned()]),
            Err(AdminError::InvalidOrder)
        ));
        assert!(matches!(
            svc.reorder_sections(&["sport".to_owned(), "sport".to_owned(), "weather".to_owned()]),
            Err(AdminError::InvalidOrder)
        ));
    }

    #[test]
    fn set_section_enabled_toggles_rotation_inclusion() {
        let mut svc = service();
        svc.add_section(NewSection::new("News", 200, "https://example.com/news"))
            .unwrap();
        let disabled = svc.set_section_enabled("news", false).unwrap();
        assert!(!disabled.enabled);
        assert!(svc.config().rss_feeds.is_empty());
        let enabled = svc.set_section_enabled("news", true).unwrap();
        assert!(enabled.enabled);
        assert_eq!(svc.config().rss_feeds.len(), 1);
    }

    #[test]
    fn rotation_settings_are_validated() {
        let mut svc = service();
        svc.add_section(NewSection::new("News", 200, "https://example.com/news"))
            .unwrap();
        assert!(matches!(
            svc.set_page_dwell_seconds(0),
            Err(AdminError::InvalidDwell)
        ));
        let mut rotation = svc.config().rotation.clone();
        rotation.index_page = 200;
        assert!(matches!(
            svc.set_rotation(rotation),
            Err(AdminError::IndexPageOverlap { .. })
        ));
        let mut rotation = svc.config().rotation.clone();
        rotation.include_index = false;
        rotation.index_page = 200;
        assert!(svc.set_rotation(rotation).is_ok());
        svc.set_page_dwell_seconds(15).unwrap();
        assert_eq!(svc.config().rotation.page_dwell_seconds, 15);
        svc.set_include_index(false).unwrap();
        assert!(!svc.config().rotation.include_index);
    }

    #[test]
    fn save_requires_path_and_writes_file() {
        let mut svc = service();
        assert!(matches!(svc.save(), Err(AdminError::NoConfigPath)));

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "telefact-admin-{}-{nanos}.json",
            std::process::id()
        ));
        svc = AdminService::new(ConfigSettings::default(), Some(path.clone()));
        svc.add_section(NewSection::new("News", 200, "https://example.com/news"))
            .unwrap();
        svc.save().unwrap();
        let loaded = ConfigSettings::load_from(&path).unwrap();
        assert_eq!(loaded.sections.len(), 1);
        assert_eq!(loaded.sections[0].id, "news");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn explicit_id_is_used_and_duplicates_rejected() {
        let mut svc = service();
        let mut draft = NewSection::new("News", 200, "https://example.com/news");
        draft.id = Some("world".to_owned());
        let created = svc.add_section(draft).unwrap();
        assert_eq!(created.id, "world");
        let mut duplicate = NewSection::new("Other", 300, "https://example.com/other");
        duplicate.id = Some("world".to_owned());
        assert!(matches!(
            svc.add_section(duplicate),
            Err(AdminError::DuplicateId(id)) if id == "world"
        ));
    }
}
