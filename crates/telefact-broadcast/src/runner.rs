//! Real-time frame loop: renders the rotation on the frame clock and feeds
//! raw RGBA frames to one FFmpeg sidecar per output target (local recording
//! and/or RTMP).
//!
//! Pacing is anchored to the runtime's Unix start timestamp using the exact
//! rational frame helper (`frames_to_nanos`), so fractional frame durations
//! never drift. If encoding or rendering temporarily falls behind, the loop
//! catches up by frame index instead of sleeping negative time; the header
//! timestamp and rotation page for each frame are derived from that frame's
//! nominal boundary, keeping the output aligned with the schedule.

use crate::ffmpeg::{FfmpegSpec, FfmpegSupervisor, OutputError, OutputTarget, SupervisorStats};
use crate::playlist::{MusicPlaylist, PlaylistError, PlaylistFile};
use crate::runtime::{BroadcastRuntime, RuntimeError};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use telefact_core::timing::{frame_index_at, unix_nanos_now};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RunnerError {
    #[error(transparent)]
    Runtime(#[from] RuntimeError),
    #[error(transparent)]
    Output(#[from] OutputError),
    #[error(transparent)]
    Playlist(#[from] PlaylistError),
    #[error("at least one broadcast output target is required")]
    NoTargets,
}

/// Frame-loop controls. All optional; defaults run until stopped.
#[derive(Debug, Clone, Default)]
pub struct RunnerOptions {
    /// Stop cleanly after pushing this many frames.
    pub max_frames: Option<u64>,
    /// External stop flag (checked before each frame).
    pub stop: Option<Arc<AtomicBool>>,
    /// How often the feed worker checks for due refreshes.
    pub feed_poll_interval: Duration,
    /// Seed for optional music shuffle; `None` derives one from the start time.
    pub music_shuffle_seed: Option<u64>,
}

impl RunnerOptions {
    pub fn feed_poll_interval_or_default(&self) -> Duration {
        if self.feed_poll_interval.is_zero() {
            Duration::from_secs(15)
        } else {
            self.feed_poll_interval
        }
    }
}

/// Counters from one runner session. Frame counters are summed across all
/// output targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunSummary {
    pub frames: u64,
    pub frames_written: u64,
    pub frames_dropped: u64,
    pub reconnects: u64,
    pub spawn_failures: u64,
}

/// Owns the FFmpeg sidecars, temporary music playlist and frame loop.
pub struct BroadcastRunner {
    runtime: BroadcastRuntime,
    supervisors: Vec<FfmpegSupervisor>,
    /// Kept alive while sidecars may still read the concat list.
    _playlist: Option<PlaylistFile>,
    music_tracks: usize,
    options: RunnerOptions,
}

impl BroadcastRunner {
    /// Build one FFmpeg command/sidecar per output target plus the shared
    /// music playlist for `runtime`.
    pub fn new<I>(
        runtime: BroadcastRuntime,
        targets: I,
        options: RunnerOptions,
    ) -> Result<Self, RunnerError>
    where
        I: IntoIterator<Item = OutputTarget>,
    {
        let settings = runtime.config()?;
        let broadcast = &settings.broadcast;
        let seed = options.music_shuffle_seed.unwrap_or_else(|| {
            runtime
                .start_unix_nanos()
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        });

        let music_dir = broadcast.music_dir.trim();
        let (playlist, music_tracks) = if music_dir.is_empty() {
            (None, 0)
        } else {
            let discovered =
                MusicPlaylist::discover(Path::new(music_dir), broadcast.shuffle_music, seed)?;
            let tracks = discovered.len();
            if tracks == 0 {
                (None, 0)
            } else {
                (Some(discovered.write_temp_file()?), tracks)
            }
        };

        let playlist_path = playlist.as_ref().map(|file| file.path());
        let mut supervisors = Vec::new();
        for target in targets {
            let spec = FfmpegSpec::build(broadcast, &target, playlist_path)?;
            supervisors.push(FfmpegSupervisor::new(spec));
        }
        if supervisors.is_empty() {
            return Err(RunnerError::NoTargets);
        }

        Ok(Self {
            runtime,
            supervisors,
            _playlist: playlist,
            music_tracks,
            options,
        })
    }

    /// FFmpeg specifications in target order.
    pub fn specs(&self) -> Vec<&FfmpegSpec> {
        self.supervisors
            .iter()
            .map(FfmpegSupervisor::spec)
            .collect()
    }

    pub fn music_tracks(&self) -> usize {
        self.music_tracks
    }

    pub fn runtime(&self) -> &BroadcastRuntime {
        &self.runtime
    }

    /// Summed counters across all output sidecars.
    pub fn stats(&self) -> SupervisorStats {
        let mut total = SupervisorStats::default();
        for supervisor in &self.supervisors {
            let stats = supervisor.stats();
            total.frames_written += stats.frames_written;
            total.frames_dropped += stats.frames_dropped;
            total.spawn_attempts += stats.spawn_attempts;
            total.spawn_failures += stats.spawn_failures;
            total.reconnects += stats.reconnects;
            total.encoder_exits += stats.encoder_exits;
        }
        total
    }

    /// Run the broadcast loop until `max_frames`, the stop flag, or an error.
    ///
    /// A background feed worker refreshes due sections while frames are
    /// rendered from the shared runtime, so admin/config changes apply live.
    pub fn run(&mut self) -> Result<RunSummary, RunnerError> {
        let worker = self
            .runtime
            .spawn_worker(self.options.feed_poll_interval_or_default());
        let max_frames = self.options.max_frames.unwrap_or(u64::MAX);
        let started = Instant::now();
        let fps = self.runtime.fps();
        let schedule_start = self.runtime.start_unix_nanos();
        // Join the live schedule at the current frame rather than replaying
        // setup time as a burst of back-to-back frames into the encoder.
        let base_frame = frame_index_at(unix_nanos_now(), schedule_start, fps);
        let mut frames = 0u64;

        let loop_result = (|| -> Result<(), RunnerError> {
            while frames < max_frames {
                if self
                    .options
                    .stop
                    .as_ref()
                    .is_some_and(|flag| flag.load(Ordering::Relaxed))
                {
                    break;
                }
                let frame_start = self
                    .runtime
                    .frame_start_nanos(base_frame.saturating_add(frames));
                wait_until_unix_nanos(frame_start);
                let snapshot = self.runtime.snapshot_at(frame_start)?;
                let frame = self.runtime.render_snapshot(&snapshot);
                let now_ms = started.elapsed().as_millis() as u64;
                for supervisor in &mut self.supervisors {
                    supervisor.push_frame(frame.pixels(), now_ms)?;
                }
                frames += 1;
            }
            Ok(())
        })();

        worker.shutdown();
        let mut shutdown_error: Option<OutputError> = None;
        for supervisor in &mut self.supervisors {
            if let Err(err) = supervisor.shutdown() {
                if shutdown_error.is_none() {
                    shutdown_error = Some(err);
                }
            }
        }

        match (loop_result, shutdown_error) {
            (Err(err), _) => Err(err),
            (Ok(()), Some(err)) => Err(err.into()),
            (Ok(()), None) => {
                let stats = self.stats();
                Ok(RunSummary {
                    frames,
                    frames_written: stats.frames_written,
                    frames_dropped: stats.frames_dropped,
                    reconnects: stats.reconnects,
                    spawn_failures: stats.spawn_failures,
                })
            }
        }
    }

    /// Render and offer one explicit frame index (used by deterministic tests
    /// and tools that drive their own clock).
    pub fn push_frame_index(&mut self, frame_index: u64) -> Result<(), RunnerError> {
        let frame_start = self.runtime.frame_start_nanos(frame_index);
        let snapshot = self.runtime.snapshot_at(frame_start)?;
        let frame = self.runtime.render_snapshot(&snapshot);
        let now_ms = frame_start / 1_000_000;
        for supervisor in &mut self.supervisors {
            supervisor.push_frame(frame.pixels(), now_ms)?;
        }
        Ok(())
    }
}

fn wait_until_unix_nanos(deadline: u64) {
    loop {
        let now = unix_nanos_now();
        if now >= deadline {
            return;
        }
        let remaining = deadline - now;
        // Small slices keep frame starts close to the exact boundary without
        // busy-spinning; catches up immediately if the loop fell behind.
        thread::sleep(Duration::from_nanos(remaining.min(2_000_000)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::FeedFetcher;
    use crate::ffmpeg::{EncoderProcess, ProcessExit, ProcessSpawner};
    use std::sync::atomic::AtomicUsize;
    use telefact_core::{ConfigSettings, RssFeed};

    struct NoFeeds;

    impl FeedFetcher for NoFeeds {
        fn fetch(&self, _url: &str) -> Result<RssFeed, String> {
            Err("unused".to_owned())
        }
    }

    struct CountingProcess {
        writes: Arc<AtomicUsize>,
        closed: bool,
    }

    impl EncoderProcess for CountingProcess {
        fn write_all(&mut self, data: &[u8]) -> std::io::Result<()> {
            if data.is_empty() || self.closed {
                return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "empty"));
            }
            self.writes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn try_wait(&mut self) -> std::io::Result<Option<ProcessExit>> {
            Ok(if self.closed {
                Some(ProcessExit {
                    code: Some(0),
                    success: true,
                })
            } else {
                None
            })
        }

        fn kill(&mut self) -> std::io::Result<()> {
            Ok(())
        }

        fn wait(&mut self) -> std::io::Result<ProcessExit> {
            Ok(ProcessExit {
                code: Some(0),
                success: true,
            })
        }

        fn close_stdin(&mut self) {
            self.closed = true;
        }
    }

    struct CountingSpawner {
        writes: Arc<AtomicUsize>,
        spawns: Arc<AtomicUsize>,
    }

    impl ProcessSpawner for CountingSpawner {
        fn spawn(&self, _spec: &FfmpegSpec) -> Result<Box<dyn EncoderProcess>, OutputError> {
            self.spawns.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(CountingProcess {
                writes: self.writes.clone(),
                closed: false,
            }))
        }
    }

    fn test_runtime() -> BroadcastRuntime {
        let config = ConfigSettings {
            broadcast: telefact_core::BroadcastSettings {
                music_dir: String::new(),
                ..telefact_core::BroadcastSettings::default()
            },
            ..ConfigSettings::default()
        };
        BroadcastRuntime::new(config, None, None, Arc::new(NoFeeds), 1_000_000_000).unwrap()
    }

    fn test_spec(runtime: &BroadcastRuntime, name: &str) -> FfmpegSpec {
        let settings = runtime.config().unwrap();
        let target =
            OutputTarget::File(std::env::temp_dir().join(format!("telefact-runner-{name}.mp4")));
        FfmpegSpec::build(&settings.broadcast, &target, None).unwrap()
    }

    #[test]
    fn wait_helper_returns_immediately_for_past_deadline() {
        let before = unix_nanos_now();
        wait_until_unix_nanos(before.saturating_sub(1));
        assert!(unix_nanos_now() >= before);
    }

    #[test]
    fn runner_options_default_poll_interval_is_15_seconds() {
        let options = RunnerOptions::default();
        assert_eq!(
            options.feed_poll_interval_or_default(),
            Duration::from_secs(15)
        );
        let custom = RunnerOptions {
            feed_poll_interval: Duration::from_secs(3),
            ..RunnerOptions::default()
        };
        assert_eq!(
            custom.feed_poll_interval_or_default(),
            Duration::from_secs(3)
        );
    }

    #[test]
    fn runner_requires_at_least_one_target() {
        let runtime = test_runtime();
        let err = BroadcastRunner::new(
            runtime,
            Vec::<OutputTarget>::new(),
            RunnerOptions::default(),
        )
        .err()
        .unwrap();
        assert!(matches!(err, RunnerError::NoTargets));
    }

    #[test]
    fn runner_stops_on_pre_set_flag_without_spawning_or_writing() {
        let writes = Arc::new(AtomicUsize::new(0));
        let spawns = Arc::new(AtomicUsize::new(0));
        let spawner = Arc::new(CountingSpawner {
            writes: writes.clone(),
            spawns: spawns.clone(),
        });
        let runtime = test_runtime();
        let spec = test_spec(&runtime, "stop");
        let supervisor = FfmpegSupervisor::with_spawner(spec, spawner);
        let stop = Arc::new(AtomicBool::new(true));
        let mut runner = BroadcastRunner {
            runtime,
            supervisors: vec![supervisor],
            _playlist: None,
            music_tracks: 0,
            options: RunnerOptions {
                max_frames: None,
                stop: Some(stop),
                ..RunnerOptions::default()
            },
        };
        let summary = runner.run().unwrap();
        assert_eq!(summary.frames, 0);
        assert_eq!(spawns.load(Ordering::SeqCst), 0);
        assert_eq!(writes.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn runner_renders_and_pushes_each_requested_frame() {
        let writes = Arc::new(AtomicUsize::new(0));
        let spawns = Arc::new(AtomicUsize::new(0));
        let spawner = Arc::new(CountingSpawner {
            writes: writes.clone(),
            spawns: spawns.clone(),
        });
        let runtime = test_runtime();
        let spec = test_spec(&runtime, "frames");
        let supervisor = FfmpegSupervisor::with_spawner(spec, spawner);
        let mut runner = BroadcastRunner {
            runtime,
            supervisors: vec![supervisor],
            _playlist: None,
            music_tracks: 0,
            options: RunnerOptions::default(),
        };
        runner.push_frame_index(0).unwrap();
        runner.push_frame_index(25).unwrap();
        assert_eq!(spawns.load(Ordering::SeqCst), 1);
        assert_eq!(writes.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn runner_pushes_each_frame_to_every_output_target() {
        let writes = Arc::new(AtomicUsize::new(0));
        let spawns = Arc::new(AtomicUsize::new(0));
        let spawner = Arc::new(CountingSpawner {
            writes: writes.clone(),
            spawns: spawns.clone(),
        });
        let runtime = test_runtime();
        let first =
            FfmpegSupervisor::with_spawner(test_spec(&runtime, "multi-file"), spawner.clone());
        let second =
            FfmpegSupervisor::with_spawner(test_spec(&runtime, "multi-stream"), spawner.clone());
        let mut runner = BroadcastRunner {
            runtime,
            supervisors: vec![first, second],
            _playlist: None,
            music_tracks: 0,
            options: RunnerOptions::default(),
        };
        assert_eq!(runner.specs().len(), 2);
        runner.push_frame_index(0).unwrap();
        runner.push_frame_index(1).unwrap();
        // Two sidecars each receive both frames.
        assert_eq!(spawns.load(Ordering::SeqCst), 2);
        assert_eq!(writes.load(Ordering::SeqCst), 4);
        assert_eq!(runner.stats().frames_written, 4);
    }
}
