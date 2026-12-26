//! Deterministic timing and alignment helpers.
//!
//! Everything here takes explicit timestamps/frame numbers rather than reading
//! the wall clock, so broadcast scheduling and tests stay aligned and
//! reproducible. Callers sample `unix_nanos_now()` / `unix_secs_now()` at the
//! edge and pass the value in.

use crate::rotation::RotationSlot;

const NANOS_PER_SECOND: u128 = 1_000_000_000;

/// Current Unix time in whole seconds.
pub fn unix_secs_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Current Unix time in nanoseconds.
pub fn unix_nanos_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

/// Exact rational frame count for an elapsed duration, with no accumulated
/// rounding drift: `floor(elapsed_nanos * fps / 1_000_000_000)`.
pub fn nanos_to_frames(elapsed_nanos: u64, fps: u32) -> u64 {
    let fps = fps.max(1) as u128;
    (elapsed_nanos as u128 * fps / NANOS_PER_SECOND) as u64
}

/// Exact rational timestamp of a frame boundary:
/// `floor(frames * 1_000_000_000 / fps)`.
pub fn frames_to_nanos(frames: u64, fps: u32) -> u64 {
    let fps = fps.max(1) as u128;
    (frames as u128 * NANOS_PER_SECOND / fps) as u64
}

/// Nominal duration of one frame in nanoseconds (floored).
///
/// Use [`frames_to_nanos`] / [`frame_index_at`] for schedule math instead of
/// multiplying this value, so fractional frame durations (e.g. 24 or 30 fps)
/// do not accumulate drift.
pub fn frame_duration_nanos(fps: u32) -> u64 {
    frames_to_nanos(1, fps)
}

/// Frame index at `now_nanos` for a stream that started at `start_nanos`.
pub fn frame_index_at(now_nanos: u64, start_nanos: u64, fps: u32) -> u64 {
    nanos_to_frames(now_nanos.saturating_sub(start_nanos), fps)
}

/// Frame-accurate clock anchored to a fixed start instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameClock {
    start_unix_nanos: u64,
    fps: u32,
}

impl FrameClock {
    pub fn new(start_unix_nanos: u64, fps: u32) -> Self {
        Self {
            start_unix_nanos,
            fps: fps.max(1),
        }
    }

    pub fn start_unix_nanos(&self) -> u64 {
        self.start_unix_nanos
    }

    pub fn fps(&self) -> u32 {
        self.fps
    }

    /// Index of the frame that should be on screen at `now_unix_nanos`.
    pub fn frame_index(&self, now_unix_nanos: u64) -> u64 {
        frame_index_at(now_unix_nanos, self.start_unix_nanos, self.fps)
    }

    /// Absolute start time of `frame`.
    pub fn frame_start_nanos(&self, frame: u64) -> u64 {
        self.start_unix_nanos
            .saturating_add(frames_to_nanos(frame, self.fps))
    }

    /// Absolute time at which `frame` should be replaced by the next frame.
    pub fn frame_deadline_nanos(&self, frame: u64) -> u64 {
        self.frame_start_nanos(frame.saturating_add(1))
    }

    /// Absolute start time of the next frame after `now_unix_nanos`.
    pub fn next_frame_start_nanos(&self, now_unix_nanos: u64) -> u64 {
        let frame = self.frame_index(now_unix_nanos);
        self.frame_deadline_nanos(frame)
    }

    /// How far `now_unix_nanos` is into the current frame.
    pub fn elapsed_nanos_in_frame(&self, now_unix_nanos: u64) -> u64 {
        let frame = self.frame_index(now_unix_nanos);
        now_unix_nanos.saturating_sub(self.frame_start_nanos(frame))
    }
}

/// Frame span of one carousel slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotSpan {
    pub slot_index: usize,
    /// First frame of this slot within one full rotation cycle.
    pub start_frame: u64,
    /// Number of frames this slot is held (dwell seconds * fps, at least 1).
    pub frames: u64,
}

/// Position of a frame within the carousel rotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotPosition {
    pub slot_index: usize,
    /// Frame offset within the current slot.
    pub frame_in_slot: u64,
    /// Total frames of the current slot.
    pub slot_frames: u64,
    /// Zero-based rotation cycle count.
    pub cycle: u64,
    /// Frame offset within the current cycle.
    pub cycle_frame: u64,
}

/// Expand rotation slots into frame spans using `dwell_seconds * fps`.
pub fn build_slot_timeline(slots: &[RotationSlot], fps: u32) -> Vec<SlotSpan> {
    let fps = fps.max(1) as u64;
    let mut spans = Vec::with_capacity(slots.len());
    let mut start_frame = 0u64;
    for (slot_index, slot) in slots.iter().enumerate() {
        let frames = u64::from(slot.dwell_seconds.max(1)) * fps;
        spans.push(SlotSpan {
            slot_index,
            start_frame,
            frames,
        });
        start_frame = start_frame.saturating_add(frames);
    }
    spans
}

/// Locate the slot active at `frame_index`, wrapping by rotation cycle.
pub fn slot_at_frame(timeline: &[SlotSpan], frame_index: u64) -> Option<SlotPosition> {
    let total: u64 = timeline.iter().map(|span| span.frames).sum();
    if total == 0 {
        return None;
    }
    let cycle = frame_index / total;
    let cycle_frame = frame_index % total;
    for span in timeline {
        let end = span.start_frame.saturating_add(span.frames);
        if cycle_frame >= span.start_frame && cycle_frame < end {
            return Some(SlotPosition {
                slot_index: span.slot_index,
                frame_in_slot: cycle_frame - span.start_frame,
                slot_frames: span.frames,
                cycle,
                cycle_frame,
            });
        }
    }
    None
}

/// Locate the slot active at `now_unix_nanos` for a rotation that started at
/// `start_unix_nanos`.
pub fn slot_at_time(
    timeline: &[SlotSpan],
    fps: u32,
    start_unix_nanos: u64,
    now_unix_nanos: u64,
) -> Option<SlotPosition> {
    let frame = frame_index_at(now_unix_nanos, start_unix_nanos, fps);
    slot_at_frame(timeline, frame)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Format Unix seconds as the Teletext header timestamp `DD Mon HH:MM` (UTC).
pub fn format_timestamp_utc(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let secs_of_day = unix_secs % 86_400;
    let (_, month, day) = civil_from_days(days);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    format!(
        "{:02} {} {:02}:{:02}",
        day,
        MONTHS[(month - 1) as usize],
        hour,
        minute
    )
}

/// Convert days since 1970-01-01 to `(year, month, day)` using Howard
/// Hinnant's civil-from-days algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(section: &str, page: u16, dwell_seconds: u32) -> RotationSlot {
        RotationSlot {
            section_id: Some(section.to_owned()),
            label: section.to_owned(),
            page_number: page,
            dwell_seconds,
        }
    }

    #[test]
    fn frame_math_is_exact_rational_without_drift() {
        assert_eq!(frame_duration_nanos(25), 40_000_000);
        assert_eq!(nanos_to_frames(1_000_000_000, 25), 25);
        assert_eq!(frames_to_nanos(25, 25), 1_000_000_000);
        // 30 fps has a non-integer frame duration; 90 frames must still land
        // exactly on the 3 second boundary.
        assert_eq!(frames_to_nanos(1, 30), 33_333_333);
        assert_eq!(nanos_to_frames(3_000_000_000, 30), 90);
        assert_eq!(frames_to_nanos(90, 30), 3_000_000_000);
        // Zero fps is clamped to 1 rather than dividing by zero.
        assert_eq!(frames_to_nanos(2, 0), 2_000_000_000);
    }

    #[test]
    fn frame_index_matches_absolute_schedule() {
        let start = 1_000_000_000u64;
        let fps = 25;
        assert_eq!(frame_index_at(start, start, fps), 0);
        assert_eq!(frame_index_at(start + 39_999_999, start, fps), 0);
        assert_eq!(frame_index_at(start + 40_000_000, start, fps), 1);
        assert_eq!(frame_index_at(start + 1_000_000_000, start, fps), 25);
        // Before the start instant the stream stays on frame 0.
        assert_eq!(frame_index_at(start - 5, start, fps), 0);
    }

    #[test]
    fn frame_clock_deadlines_and_elapsed() {
        let clock = FrameClock::new(5_000_000_000, 25);
        assert_eq!(clock.fps(), 25);
        assert_eq!(clock.frame_start_nanos(2), 5_080_000_000);
        assert_eq!(clock.frame_deadline_nanos(2), 5_120_000_000);
        let now = 5_090_000_000;
        assert_eq!(clock.frame_index(now), 2);
        assert_eq!(clock.next_frame_start_nanos(now), 5_120_000_000);
        assert_eq!(clock.elapsed_nanos_in_frame(now), 10_000_000);
    }

    #[test]
    fn slot_timeline_aligns_dwell_to_frames() {
        let slots = vec![slot("index", 100, 2), slot("news", 200, 3)];
        let timeline = build_slot_timeline(&slots, 25);
        assert_eq!(
            timeline,
            vec![
                SlotSpan {
                    slot_index: 0,
                    start_frame: 0,
                    frames: 50,
                },
                SlotSpan {
                    slot_index: 1,
                    start_frame: 50,
                    frames: 75,
                },
            ]
        );
    }

    #[test]
    fn slot_at_frame_switches_on_exact_boundaries_and_wraps() {
        let slots = vec![slot("index", 100, 2), slot("news", 200, 3)];
        let timeline = build_slot_timeline(&slots, 25);
        let first = slot_at_frame(&timeline, 0).unwrap();
        assert_eq!(first.slot_index, 0);
        assert_eq!(first.frame_in_slot, 0);
        assert_eq!(first.cycle, 0);

        let last_of_first = slot_at_frame(&timeline, 49).unwrap();
        assert_eq!(last_of_first.slot_index, 0);
        assert_eq!(last_of_first.frame_in_slot, 49);

        let first_of_second = slot_at_frame(&timeline, 50).unwrap();
        assert_eq!(first_of_second.slot_index, 1);
        assert_eq!(first_of_second.frame_in_slot, 0);
        assert_eq!(first_of_second.slot_frames, 75);

        let wrapped = slot_at_frame(&timeline, 125).unwrap();
        assert_eq!(wrapped.slot_index, 0);
        assert_eq!(wrapped.cycle, 1);
        assert_eq!(wrapped.cycle_frame, 0);
    }

    #[test]
    fn slot_at_time_uses_absolute_frame_index() {
        let slots = vec![slot("index", 100, 1), slot("news", 200, 1)];
        let timeline = build_slot_timeline(&slots, 25);
        let start = 10_000_000_000u64;
        let pos = slot_at_time(&timeline, 25, start, start + 1_000_000_000).unwrap();
        assert_eq!(pos.slot_index, 1);
        assert_eq!(pos.cycle, 0);
        let pos = slot_at_time(&timeline, 25, start, start + 2_000_000_000).unwrap();
        assert_eq!(pos.slot_index, 0);
        assert_eq!(pos.cycle, 1);
    }

    #[test]
    fn empty_timeline_has_no_slot() {
        assert!(slot_at_frame(&[], 0).is_none());
        assert!(slot_at_time(&[], 25, 0, 1_000_000_000).is_none());
    }

    #[test]
    fn format_timestamp_matches_chrome_layout() {
        assert_eq!(format_timestamp_utc(946_684_800), "01 Jan 00:00");
        // 2026-12-22 12:00:00 UTC
        assert_eq!(format_timestamp_utc(1_797_940_800), "22 Dec 12:00");
        // Leap day
        assert_eq!(format_timestamp_utc(1_709_164_800), "29 Feb 00:00");
    }
}
