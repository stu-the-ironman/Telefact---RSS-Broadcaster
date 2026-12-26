//! Frame-accurate carousel schedule.
//!
//! Slots come from `telefact_core::rotation::build_rotation` and their dwell
//! is converted to whole frame spans with `build_slot_timeline`. Position is
//! evaluated from an anchor timestamp plus exact rational frame math, so
//! fractional frame durations never accumulate drift.

use telefact_core::rotation::{build_rotation, RotationSlot};
use telefact_core::timing::{
    build_slot_timeline, frame_index_at, slot_at_frame, SlotPosition, SlotSpan,
};
use telefact_core::ConfigSettings;

/// Carousel schedule anchored to an explicit start/anchor instant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RotationSchedule {
    fps: u32,
    slots: Vec<RotationSlot>,
    timeline: Vec<SlotSpan>,
    /// Instant at which `anchor_cycle_frame` was on screen (frame boundary).
    anchor_unix_nanos: u64,
    /// Frame offset inside one rotation cycle at `anchor_unix_nanos`.
    anchor_cycle_frame: u64,
}

impl RotationSchedule {
    /// Build a fresh schedule starting at slot 0 at `start_unix_nanos`.
    pub fn new(config: &ConfigSettings, fps: u32, start_unix_nanos: u64) -> Self {
        let fps = fps.max(1);
        let slots = build_rotation(config);
        let timeline = build_slot_timeline(&slots, fps);
        Self {
            fps,
            slots,
            timeline,
            anchor_unix_nanos: start_unix_nanos,
            anchor_cycle_frame: 0,
        }
    }

    pub fn fps(&self) -> u32 {
        self.fps
    }

    pub fn slots(&self) -> &[RotationSlot] {
        &self.slots
    }

    pub fn timeline(&self) -> &[SlotSpan] {
        &self.timeline
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Total frames in one full rotation cycle.
    pub fn cycle_frames(&self) -> u64 {
        self.timeline.iter().map(|span| span.frames).sum()
    }

    /// Position within the timeline at `now_unix_nanos`.
    pub fn position_at(&self, now_unix_nanos: u64) -> Option<SlotPosition> {
        let elapsed = frame_index_at(now_unix_nanos, self.anchor_unix_nanos, self.fps);
        let frame = self.anchor_cycle_frame.saturating_add(elapsed);
        slot_at_frame(&self.timeline, frame)
    }

    /// Active rotation slot at `now_unix_nanos`.
    pub fn slot_at(&self, now_unix_nanos: u64) -> Option<&RotationSlot> {
        self.position_at(now_unix_nanos)
            .and_then(|pos| self.slots.get(pos.slot_index))
    }

    /// Reload the rotation after a live configuration change.
    ///
    /// If the slot that was active at `now_unix_nanos` (matched by section id
    /// and page number) still exists in the new rotation, it stays active and
    /// keeps its elapsed dwell within the frame-accurate timeline. Otherwise
    /// the new rotation starts from slot 0. Changes to dwell/order take effect
    /// from the reload instant without replaying older schedule positions.
    pub fn reload(&mut self, config: &ConfigSettings, now_unix_nanos: u64) {
        let current = self.position_at(now_unix_nanos).and_then(|pos| {
            self.slots
                .get(pos.slot_index)
                .map(|slot| (slot.clone(), pos.frame_in_slot))
        });

        let new_slots = build_rotation(config);
        let new_timeline = build_slot_timeline(&new_slots, self.fps);

        if let Some((slot, elapsed_frames)) = current {
            if let Some(index) = new_slots.iter().position(|candidate| {
                candidate.section_id == slot.section_id && candidate.page_number == slot.page_number
            }) {
                let span = new_timeline[index];
                let elapsed = elapsed_frames.min(span.frames.saturating_sub(1));
                self.slots = new_slots;
                self.timeline = new_timeline;
                self.anchor_unix_nanos = now_unix_nanos;
                self.anchor_cycle_frame = span.start_frame.saturating_add(elapsed);
                return;
            }
        }

        self.slots = new_slots;
        self.timeline = new_timeline;
        self.anchor_unix_nanos = now_unix_nanos;
        self.anchor_cycle_frame = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use telefact_core::admin::{AdminService, NewSection};

    fn service() -> AdminService {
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
        service.set_page_dwell_seconds(2).unwrap();
        // Keep the test timeline small: one story page per section.
        for id in ["news", "sport"] {
            service
                .update_section(
                    id,
                    telefact_core::admin::SectionUpdate {
                        max_items: Some(1),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        service
    }

    #[test]
    fn timeline_uses_exact_frame_spans_for_dwell() {
        let svc = service();
        let schedule = RotationSchedule::new(svc.config(), 25, 1_000_000_000);
        let slots = schedule.slots();
        assert_eq!(slots.len(), 3);
        assert_eq!(schedule.timeline().len(), 3);
        assert!(schedule
            .timeline()
            .iter()
            .all(|span| span.frames == 50 && span.start_frame % 50 == 0));
        assert_eq!(schedule.cycle_frames(), 150);
    }

    #[test]
    fn switches_only_on_exact_frame_boundaries() {
        let svc = service();
        let start = 5_000_000_000u64;
        let schedule = RotationSchedule::new(svc.config(), 25, start);
        let frame = 40_000_000u64;

        assert_eq!(
            schedule.slot_at(start + 49 * frame).unwrap().page_number,
            100
        );
        assert_eq!(
            schedule.slot_at(start + 50 * frame).unwrap().page_number,
            200
        );
        assert_eq!(
            schedule.slot_at(start + 99 * frame).unwrap().page_number,
            200
        );
        assert_eq!(
            schedule.slot_at(start + 100 * frame).unwrap().page_number,
            300
        );
        let wrapped = schedule.position_at(start + 150 * frame).unwrap();
        assert_eq!(schedule.slots()[wrapped.slot_index].page_number, 100);
        assert_eq!(wrapped.cycle, 1);
        assert_eq!(wrapped.cycle_frame, 0);
    }

    #[test]
    fn position_before_anchor_stays_on_first_frame() {
        let svc = service();
        let start = 5_000_000_000u64;
        let schedule = RotationSchedule::new(svc.config(), 25, start);
        let pos = schedule.position_at(start - 1_000_000_000).unwrap();
        assert_eq!(pos.slot_index, 0);
        assert_eq!(pos.frame_in_slot, 0);
    }

    #[test]
    fn reload_keeps_current_page_and_elapsed_dwell() {
        let mut svc = service();
        let start = 10_000_000_000u64;
        let mut schedule = RotationSchedule::new(svc.config(), 25, start);
        let now = start + 60 * 40_000_000; // 10 frames into slot 1 (News, page 200)

        let before = schedule.position_at(now).unwrap();
        assert_eq!(schedule.slots()[before.slot_index].page_number, 200);
        assert_eq!(before.frame_in_slot, 10);

        // Reorder Sport before News while News is on screen.
        svc.reorder_sections(&["sport".to_owned(), "news".to_owned()])
            .unwrap();
        schedule.reload(svc.config(), now);

        let after = schedule.position_at(now).unwrap();
        assert_eq!(schedule.slots()[after.slot_index].page_number, 200);
        assert_eq!(after.frame_in_slot, 10);
        // 40 frames remain in News's 50-frame dwell. In the new order
        // [index, Sport, News], News is last, so the cycle wraps to the index.
        assert_eq!(
            schedule.slot_at(now + 39 * 40_000_000).unwrap().page_number,
            200
        );
        assert_eq!(
            schedule.slot_at(now + 40 * 40_000_000).unwrap().page_number,
            100
        );
        assert_eq!(
            schedule.slot_at(now + 90 * 40_000_000).unwrap().page_number,
            300
        );
    }

    #[test]
    fn reload_resets_to_first_slot_when_current_page_is_removed() {
        let mut svc = service();
        let start = 10_000_000_000u64;
        let mut schedule = RotationSchedule::new(svc.config(), 25, start);
        let now = start + 110 * 40_000_000; // inside Sport (page 300)
        assert_eq!(schedule.slot_at(now).unwrap().page_number, 300);

        svc.remove_section("sport").unwrap();
        schedule.reload(svc.config(), now);
        let pos = schedule.position_at(now).unwrap();
        assert_eq!(schedule.slots()[pos.slot_index].page_number, 100);
        assert_eq!(pos.frame_in_slot, 0);
    }

    #[test]
    fn reload_clamps_elapsed_when_new_dwell_is_shorter() {
        let mut svc = service();
        let start = 10_000_000_000u64;
        let mut schedule = RotationSchedule::new(svc.config(), 25, start);
        let now = start + 95 * 40_000_000; // 45 frames into News's 50-frame slot
        assert_eq!(schedule.position_at(now).unwrap().frame_in_slot, 45);

        svc.set_page_dwell_seconds(1).unwrap(); // 25-frame slots
        schedule.reload(svc.config(), now);
        let pos = schedule.position_at(now).unwrap();
        assert_eq!(schedule.slots()[pos.slot_index].page_number, 200);
        assert_eq!(pos.frame_in_slot, 24);
        assert_eq!(schedule.slot_at(now + 40_000_000).unwrap().page_number, 300);
    }

    #[test]
    fn empty_rotation_has_no_active_slot() {
        let mut config = ConfigSettings::default();
        config.rotation.include_index = false;
        let schedule = RotationSchedule::new(&config, 25, 0);
        assert!(schedule.is_empty());
        assert_eq!(schedule.position_at(1_000_000_000), None);
        assert_eq!(schedule.slot_at(1_000_000_000), None);
    }
}
