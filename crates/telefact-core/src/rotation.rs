use crate::config::ConfigSettings;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RotationSlot {
    /// `None` for the index page.
    pub section_id: Option<String>,
    pub label: String,
    pub page_number: u16,
    pub dwell_seconds: u32,
}

/// Expand the configured sections into the linear rotation order:
/// index page (if enabled), then each enabled section in order, one slot per
/// story page up to `max_items`.
pub fn build_rotation(config: &ConfigSettings) -> Vec<RotationSlot> {
    let dwell = config.rotation.page_dwell_seconds.max(1);
    let mut slots = Vec::new();

    if config.rotation.include_index {
        slots.push(RotationSlot {
            section_id: None,
            label: "INDEX".to_owned(),
            page_number: config.rotation.index_page,
            dwell_seconds: dwell,
        });
    }

    for section in config
        .sections
        .iter()
        .filter(|section| section.enabled && !section.feed_url.trim().is_empty())
    {
        for offset in 0..section.max_items {
            slots.push(RotationSlot {
                section_id: Some(section.id.clone()),
                label: section.label.clone(),
                page_number: section.page.saturating_add(offset as u16),
                dwell_seconds: dwell,
            });
        }
    }

    slots
}

pub struct RotationEngine {
    slots: Vec<RotationSlot>,
    cursor: usize,
}

impl RotationEngine {
    pub fn new(config: &ConfigSettings) -> Self {
        Self {
            slots: build_rotation(config),
            cursor: 0,
        }
    }

    pub fn reload(&mut self, config: &ConfigSettings) {
        let current = self.current().cloned();
        self.slots = build_rotation(config);
        if self.slots.is_empty() {
            self.cursor = 0;
            return;
        }
        if let Some(current) = current {
            if let Some(pos) = self.slots.iter().position(|slot| {
                slot.section_id == current.section_id && slot.page_number == current.page_number
            }) {
                self.cursor = pos;
                return;
            }
        }
        self.cursor = 0;
    }

    pub fn slots(&self) -> &[RotationSlot] {
        &self.slots
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn current(&self) -> Option<&RotationSlot> {
        self.slots.get(self.cursor)
    }

    pub fn current_index(&self) -> Option<usize> {
        if self.slots.is_empty() {
            None
        } else {
            Some(self.cursor)
        }
    }

    /// Jump directly to a slot index, wrapping if `index >= len()`.
    pub fn set_slot(&mut self, index: usize) -> Option<&RotationSlot> {
        if self.slots.is_empty() {
            return None;
        }
        self.cursor = index % self.slots.len();
        self.current()
    }

    pub fn advance(&mut self) -> Option<&RotationSlot> {
        if self.slots.is_empty() {
            return None;
        }
        self.cursor = (self.cursor + 1) % self.slots.len();
        self.current()
    }

    pub fn reset(&mut self) {
        self.cursor = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::admin::{AdminService, NewSection};

    fn service_with_sections() -> AdminService {
        let mut service = AdminService::new(ConfigSettings::default(), None);
        service
            .add_section(NewSection::new("News", 200, "https://example.com/news.xml"))
            .unwrap();
        service
            .add_section(NewSection::new(
                "Sport",
                300,
                "https://example.com/sport.xml",
            ))
            .unwrap();
        service
    }

    #[test]
    fn index_comes_first_then_sections_in_order() {
        let service = service_with_sections();
        let slots = build_rotation(service.config());
        assert_eq!(slots[0].page_number, 100);
        assert_eq!(slots[0].section_id, None);
        assert_eq!(slots[1].page_number, 200);
        assert_eq!(slots[1].section_id.as_deref(), Some("news"));
        assert_eq!(slots[11].page_number, 300);
        assert_eq!(slots.len(), 1 + 10 + 10);
    }

    #[test]
    fn disabled_sections_are_skipped() {
        let mut service = service_with_sections();
        service.set_section_enabled("news", false).unwrap();
        let slots = build_rotation(service.config());
        assert_eq!(slots.len(), 1 + 10);
        assert!(slots
            .iter()
            .all(|slot| slot.section_id.as_deref() != Some("news")));
    }

    #[test]
    fn include_index_can_be_disabled() {
        let mut service = service_with_sections();
        let mut rotation = service.config().rotation.clone();
        rotation.include_index = false;
        service.set_rotation(rotation).unwrap();
        let slots = build_rotation(service.config());
        assert!(slots.iter().all(|slot| slot.page_number != 100));
    }

    #[test]
    fn engine_advances_and_wraps() {
        let service = service_with_sections();
        let mut engine = RotationEngine::new(service.config());
        assert_eq!(engine.current().unwrap().page_number, 100);
        assert_eq!(engine.advance().unwrap().page_number, 200);
        for _ in 0..10 {
            engine.advance();
        }
        assert_eq!(engine.current().unwrap().page_number, 300);
        while engine.current().unwrap().page_number != 100 {
            engine.advance();
        }
        assert_eq!(engine.current().unwrap().page_number, 100);
        assert_eq!(engine.len(), 21);
    }

    #[test]
    fn engine_reload_keeps_current_page_when_still_present() {
        let mut service = service_with_sections();
        let mut engine = RotationEngine::new(service.config());
        engine.advance();
        assert_eq!(engine.current().unwrap().page_number, 200);

        service.move_section("news", 1).unwrap();
        engine.reload(service.config());
        assert_eq!(engine.current().unwrap().page_number, 200);
        assert_eq!(
            engine.current().unwrap().section_id.as_deref(),
            Some("news")
        );
    }

    #[test]
    fn engine_reload_resets_when_current_removed() {
        let mut service = service_with_sections();
        let mut engine = RotationEngine::new(service.config());
        engine.advance();
        service.remove_section("news").unwrap();
        engine.reload(service.config());
        assert_eq!(engine.current().unwrap().page_number, 100);
    }

    #[test]
    fn empty_config_yields_no_slots_when_index_disabled() {
        let mut config = ConfigSettings::default();
        config.rotation.include_index = false;
        let engine = RotationEngine::new(&config);
        assert!(engine.is_empty());
        assert_eq!(engine.current_index(), None);
    }

    #[test]
    fn set_slot_jumps_and_wraps() {
        let service = service_with_sections();
        let mut engine = RotationEngine::new(service.config());
        assert_eq!(engine.current_index(), Some(0));
        assert_eq!(engine.set_slot(11).unwrap().page_number, 300);
        assert_eq!(engine.current_index(), Some(11));
        // len == 21, so index 21 wraps to slot 0 and index 22 to slot 1.
        assert_eq!(engine.set_slot(21).unwrap().page_number, 100);
        assert_eq!(engine.set_slot(22).unwrap().page_number, 200);
        assert_eq!(engine.set_slot(0).unwrap().page_number, 100);
    }
}
