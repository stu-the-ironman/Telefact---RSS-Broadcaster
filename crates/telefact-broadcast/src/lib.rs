//! Telefact broadcast runtime: feed refresh, frame-accurate rotation, page
//! assembly, and an FFmpeg sidecar for live output or local recording.
//!
//! The crate keeps all scheduling decisions on explicit timestamps so the
//! broadcast clock, cache refresh pacing and rotation timeline stay aligned
//! and testable without sleeping or touching the network.

pub mod feed;
pub mod ffmpeg;
pub mod pages;
pub mod playlist;
pub mod runner;
pub mod runtime;
pub mod schedule;

pub use feed::{FeedFetcher, HttpFeedFetcher, RefreshCoordinator, RefreshOutcome};
pub use ffmpeg::{
    redact_text, CommandSpawner, EncoderProcess, FfmpegSpec, FfmpegSupervisor, FrameResult,
    OutputError, OutputTarget, ProcessExit, ProcessSpawner, ReconnectBackoff, RtmpTarget,
    SupervisorStats, VideoSpec,
};
pub use pages::{build_page_library, PageLibrary, SERVICE_NAME};
pub use playlist::{MusicPlaylist, PlaylistError, PlaylistFile};
pub use runner::{BroadcastRunner, RunSummary, RunnerError, RunnerOptions};
pub use runtime::{BroadcastRuntime, CacheSnapshot, FrameSnapshot, RuntimeError, WorkerHandle};
pub use schedule::RotationSchedule;
