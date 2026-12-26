//! FFmpeg sidecar command construction and supervision.
//!
//! * Raw RGBA frames at the configured fps/size are written to the encoder's
//!   stdin (`-f rawvideo -pixel_format rgba ... -i pipe:0`).
//! * Video is H.264 `yuv420p` with a 2-second GOP; audio from the optional
//!   concat playlist is AAC 48 kHz stereo.
//! * RTMP ingest URL + stream key come from the environment variable names in
//!   `BroadcastSettings`. The key is never placed in config, logs, errors or
//!   `Debug` output; FFmpeg's stderr is passed through `redact_text`.
//! * The supervisor restarts FFmpeg with exponential backoff and drops live
//!   frames while disconnected so the broadcast clock never stalls.

use std::fmt;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use telefact_core::BroadcastSettings;
use thiserror::Error;

const REDACTED: &str = "<redacted>";
/// How long shutdown waits for FFmpeg to finalise after stdin closes before
/// killing it. Prevents a stalled network encoder from blocking process exit.
const DEFAULT_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Error)]
pub enum OutputError {
    #[error("invalid broadcast video settings: {0}")]
    InvalidSettings(String),
    #[error("required environment variable {0} is not set or empty")]
    MissingEnv(String),
    #[error("RTMP ingest URL must use rtmp:// or rtmps:// and contain no whitespace")]
    InvalidRtmpUrl,
    #[error("stream key must not be empty or contain whitespace")]
    InvalidStreamKey,
    #[error("expected a raw RGBA frame of {expected} bytes, got {actual}")]
    FrameSize { expected: usize, actual: usize },
    #[error("failed to spawn encoder '{program}': {source}")]
    Spawn {
        program: String,
        #[source]
        source: io::Error,
    },
    #[error("failed to stop encoder: {0}")]
    Stop(#[source] io::Error),
}

/// Replace every occurrence of each secret with `<redacted>`.
///
/// Longer secrets are replaced first so a full URL containing the stream key
/// is redacted as one token rather than leaving a partial URL behind.
pub fn redact_text(text: &str, secrets: &[String]) -> String {
    let mut ordered: Vec<&String> = secrets.iter().filter(|s| !s.is_empty()).collect();
    ordered.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    let mut out = text.to_owned();
    for secret in ordered {
        out = out.replace(secret.as_str(), REDACTED);
    }
    out
}

/// Validated video/audio encoding parameters derived from `BroadcastSettings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoSpec {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_bitrate: String,
    pub audio_bitrate: String,
    pub loop_music: bool,
}

impl VideoSpec {
    pub fn from_broadcast(settings: &BroadcastSettings) -> Result<Self, OutputError> {
        if settings.width == 0 || settings.height == 0 {
            return Err(OutputError::InvalidSettings(format!(
                "frame dimensions must be non-zero, got {}x{}",
                settings.width, settings.height
            )));
        }
        if settings.fps == 0 {
            return Err(OutputError::InvalidSettings(
                "fps must be non-zero".to_owned(),
            ));
        }
        let video_bitrate = settings.video_bitrate.trim();
        if video_bitrate.is_empty() || video_bitrate.chars().any(char::is_whitespace) {
            return Err(OutputError::InvalidSettings(
                "video bitrate must be a non-empty single token".to_owned(),
            ));
        }
        let audio_bitrate = settings.audio_bitrate.trim();
        if audio_bitrate.is_empty() || audio_bitrate.chars().any(char::is_whitespace) {
            return Err(OutputError::InvalidSettings(
                "audio bitrate must be a non-empty single token".to_owned(),
            ));
        }
        Ok(Self {
            width: settings.width,
            height: settings.height,
            fps: settings.fps,
            video_bitrate: video_bitrate.to_owned(),
            audio_bitrate: audio_bitrate.to_owned(),
            loop_music: settings.loop_music,
        })
    }

    /// Size in bytes of one packed RGBA frame.
    pub fn frame_bytes(&self) -> Result<usize, OutputError> {
        (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| {
                OutputError::InvalidSettings("frame dimensions overflow frame byte size".to_owned())
            })
    }

    /// Two-second keyframe interval.
    pub fn gop_frames(&self) -> u32 {
        self.fps.saturating_mul(2).max(1)
    }
}

/// RTMP ingest URL and stream key. `Debug` always redacts the key.
#[derive(Clone, PartialEq, Eq)]
pub struct RtmpTarget {
    ingest_url: String,
    stream_key: String,
}

impl RtmpTarget {
    pub fn new(ingest_url: &str, stream_key: &str) -> Result<Self, OutputError> {
        let ingest = ingest_url.trim();
        if !(ingest.starts_with("rtmp://") || ingest.starts_with("rtmps://"))
            || ingest.chars().any(char::is_whitespace)
        {
            return Err(OutputError::InvalidRtmpUrl);
        }
        let key = stream_key.trim();
        if key.is_empty() || key.chars().any(char::is_whitespace) {
            return Err(OutputError::InvalidStreamKey);
        }
        Ok(Self {
            ingest_url: ingest.to_owned(),
            stream_key: key.to_owned(),
        })
    }

    pub fn ingest_url(&self) -> &str {
        &self.ingest_url
    }

    pub fn output_url(&self) -> String {
        format!(
            "{}/{}",
            self.ingest_url.trim_end_matches('/'),
            self.stream_key
        )
    }

    pub fn redacted_url(&self) -> String {
        format!("{}/{}", self.ingest_url.trim_end_matches('/'), REDACTED)
    }

    fn secret_values(&self) -> Vec<String> {
        vec![self.output_url(), self.stream_key.clone()]
    }
}

impl fmt::Debug for RtmpTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RtmpTarget")
            .field("ingest_url", &self.ingest_url)
            .field("stream_key", &REDACTED)
            .finish()
    }
}

/// Destination for the FFmpeg sidecar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputTarget {
    /// Local recording file (format inferred from extension).
    File(PathBuf),
    /// Live RTMP stream; credentials resolved from environment variables.
    Rtmp(RtmpTarget),
}

impl OutputTarget {
    /// Resolve the RTMP target from the configured environment variables.
    pub fn from_env(settings: &BroadcastSettings) -> Result<Self, OutputError> {
        Self::from_lookup(settings, |name| std::env::var(name).ok())
    }

    /// Deterministic variant of [`OutputTarget::from_env`] for tests.
    pub fn from_lookup<F>(settings: &BroadcastSettings, lookup: F) -> Result<Self, OutputError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let url_name = settings.rtmp_url_env.trim();
        if url_name.is_empty() {
            return Err(OutputError::MissingEnv(settings.rtmp_url_env.clone()));
        }
        let url = lookup(url_name)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| OutputError::MissingEnv(url_name.to_owned()))?;

        let key_name = settings.stream_key_env.trim();
        if key_name.is_empty() {
            return Err(OutputError::MissingEnv(settings.stream_key_env.clone()));
        }
        let key = lookup(key_name)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| OutputError::MissingEnv(key_name.to_owned()))?;

        Ok(Self::Rtmp(RtmpTarget::new(&url, &key)?))
    }

    /// Resolve RTMP from the configured environment variables when both are
    /// present. Returns `Ok(None)` only when both variables are absent/empty;
    /// a partially configured pair or invalid value is an error.
    pub fn from_env_optional(settings: &BroadcastSettings) -> Result<Option<Self>, OutputError> {
        Self::from_lookup_optional(settings, |name| std::env::var(name).ok())
    }

    /// Deterministic variant of [`OutputTarget::from_env_optional`].
    pub fn from_lookup_optional<F>(
        settings: &BroadcastSettings,
        lookup: F,
    ) -> Result<Option<Self>, OutputError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let url_name = settings.rtmp_url_env.trim();
        if url_name.is_empty() {
            return Err(OutputError::MissingEnv(settings.rtmp_url_env.clone()));
        }
        let key_name = settings.stream_key_env.trim();
        if key_name.is_empty() {
            return Err(OutputError::MissingEnv(settings.stream_key_env.clone()));
        }
        let url = lookup(url_name).filter(|value| !value.trim().is_empty());
        let key = lookup(key_name).filter(|value| !value.trim().is_empty());
        match (url, key) {
            (None, None) => Ok(None),
            (Some(url), Some(key)) => Ok(Some(Self::Rtmp(RtmpTarget::new(&url, &key)?))),
            (None, Some(_)) => Err(OutputError::MissingEnv(url_name.to_owned())),
            (Some(_), None) => Err(OutputError::MissingEnv(key_name.to_owned())),
        }
    }

    pub fn is_rtmp(&self) -> bool {
        matches!(self, Self::Rtmp(_))
    }

    /// Actual URL/path passed to FFmpeg (may contain the stream key).
    pub fn output_url(&self) -> String {
        match self {
            Self::File(path) => path.to_string_lossy().into_owned(),
            Self::Rtmp(target) => target.output_url(),
        }
    }

    /// Safe human-readable label with credentials removed.
    pub fn label(&self) -> String {
        match self {
            Self::File(path) => format!("file:{}", path.display()),
            Self::Rtmp(target) => format!("rtmp:{}", target.redacted_url()),
        }
    }

    fn secret_values(&self) -> Vec<String> {
        match self {
            Self::File(_) => Vec::new(),
            Self::Rtmp(target) => target.secret_values(),
        }
    }
}

/// Complete FFmpeg invocation plus secret-redaction metadata.
///
/// `args` is passed to the process unchanged; `Debug` and `redacted_args`
/// replace stream-key values with `<redacted>`.
#[derive(Clone, PartialEq, Eq)]
pub struct FfmpegSpec {
    program: String,
    args: Vec<String>,
    secrets: Vec<String>,
    frame_bytes: usize,
    width: u32,
    height: u32,
    fps: u32,
    output_label: String,
}

/// Output options that stop the FFmpeg sidecar when the rawvideo pipe closes.
///
/// `-shortest` ends a looped music input when stdin reaches EOF. Its default
/// shortest-stream buffer (10 s) can stall a real-time rawvideo pipe: FFmpeg
/// keeps encoding audio but stops draining the pipe, blocking the frame
/// writer. Setting `-shortest_buf_duration 0` disables that buffering so every
/// frame is consumed and the loop cannot deadlock. The option pair must sit
/// before the output URL.
fn shortest_output_args() -> Vec<String> {
    ["-shortest_buf_duration", "0", "-shortest"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

impl FfmpegSpec {
    /// Build the FFmpeg command for `settings`, `target` and an optional
    /// concat playlist path.
    pub fn build(
        settings: &BroadcastSettings,
        target: &OutputTarget,
        playlist: Option<&Path>,
    ) -> Result<Self, OutputError> {
        let video = VideoSpec::from_broadcast(settings)?;
        let frame_bytes = video.frame_bytes()?;
        let program = settings.ffmpeg_path.trim();
        if program.is_empty() {
            return Err(OutputError::InvalidSettings(
                "ffmpeg_path must not be empty".to_owned(),
            ));
        }

        let mut args: Vec<String> = Vec::new();
        if matches!(target, OutputTarget::File(_)) {
            args.push("-y".to_owned());
        }
        let video_size = format!("{}x{}", video.width, video.height);
        let framerate = video.fps.to_string();
        args.extend(
            [
                "-hide_banner",
                "-loglevel",
                "warning",
                "-nostdin",
                "-nostats",
                "-f",
                "rawvideo",
                "-pixel_format",
                "rgba",
                "-video_size",
                video_size.as_str(),
                "-framerate",
                framerate.as_str(),
                "-i",
                "pipe:0",
            ]
            .map(str::to_owned),
        );

        if let Some(path) = playlist {
            // Real-time pacing keeps the looping music from being decoded far
            // ahead of the paced rawvideo pipe, which otherwise fills FFmpeg's
            // bounded filter queues and aborts with ENOSPC.
            args.push("-re".to_owned());
            if video.loop_music {
                args.extend(["-stream_loop".to_owned(), "-1".to_owned()]);
            }
            args.extend([
                "-f".to_owned(),
                "concat".to_owned(),
                "-safe".to_owned(),
                "0".to_owned(),
                "-i".to_owned(),
                path.to_string_lossy().into_owned(),
            ]);
        }

        args.extend(["-map".to_owned(), "0:v:0".to_owned()]);
        if playlist.is_some() {
            args.extend([
                "-map".to_owned(),
                "1:a:0".to_owned(),
                "-c:a".to_owned(),
                "aac".to_owned(),
                "-b:a".to_owned(),
                video.audio_bitrate.clone(),
                "-ar".to_owned(),
                "48000".to_owned(),
                "-ac".to_owned(),
                "2".to_owned(),
            ]);
        } else {
            args.push("-an".to_owned());
        }

        let gop = video.gop_frames().to_string();
        args.extend([
            "-c:v".to_owned(),
            "libx264".to_owned(),
            "-preset".to_owned(),
            "veryfast".to_owned(),
            "-tune".to_owned(),
            "zerolatency".to_owned(),
            "-pix_fmt".to_owned(),
            "yuv420p".to_owned(),
            "-b:v".to_owned(),
            video.video_bitrate.clone(),
            "-g".to_owned(),
            gop.clone(),
            "-keyint_min".to_owned(),
            gop,
            "-sc_threshold".to_owned(),
            "0".to_owned(),
        ]);

        match target {
            OutputTarget::Rtmp(rtmp) => {
                if playlist.is_some() {
                    args.extend(shortest_output_args());
                }
                args.extend(["-f".to_owned(), "flv".to_owned(), rtmp.output_url()]);
            }
            OutputTarget::File(path) => {
                if playlist.is_some() {
                    args.extend(shortest_output_args());
                }
                args.push(path.to_string_lossy().into_owned());
            }
        }

        Ok(Self {
            program: program.to_owned(),
            args,
            secrets: target.secret_values(),
            frame_bytes,
            width: video.width,
            height: video.height,
            fps: video.fps,
            output_label: target.label(),
        })
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    /// Raw arguments passed to FFmpeg. May contain the stream key for RTMP.
    pub fn args(&self) -> &[String] {
        &self.args
    }

    /// Arguments with every secret value replaced by `<redacted>`.
    pub fn redacted_args(&self) -> Vec<String> {
        self.args
            .iter()
            .map(|arg| redact_text(arg, &self.secrets))
            .collect()
    }

    pub fn frame_bytes(&self) -> usize {
        self.frame_bytes
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn fps(&self) -> u32 {
        self.fps
    }

    pub fn output_label(&self) -> &str {
        &self.output_label
    }
}

impl fmt::Debug for FfmpegSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FfmpegSpec")
            .field("program", &self.program)
            .field("args", &self.redacted_args())
            .field("frame_bytes", &self.frame_bytes)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("fps", &self.fps)
            .field("output_label", &self.output_label)
            .finish()
    }
}

/// Exit information for an encoder process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessExit {
    pub code: Option<i32>,
    pub success: bool,
}

/// Minimal child-process interface so reconnect logic can be tested without
/// spawning FFmpeg.
pub trait EncoderProcess: Send {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()>;
    fn try_wait(&mut self) -> io::Result<Option<ProcessExit>>;
    fn kill(&mut self) -> io::Result<()>;
    fn wait(&mut self) -> io::Result<ProcessExit>;
    fn close_stdin(&mut self);
}

/// Factory for encoder processes.
pub trait ProcessSpawner: Send + Sync {
    fn spawn(&self, spec: &FfmpegSpec) -> Result<Box<dyn EncoderProcess>, OutputError>;
}

/// Production spawner using `std::process::Command` and piped stdio.
#[derive(Debug, Default, Clone, Copy)]
pub struct CommandSpawner;

impl ProcessSpawner for CommandSpawner {
    fn spawn(&self, spec: &FfmpegSpec) -> Result<Box<dyn EncoderProcess>, OutputError> {
        let mut command = Command::new(&spec.program);
        command
            .args(&spec.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|source| OutputError::Spawn {
            program: spec.program.clone(),
            source,
        })?;
        let stdin = child.stdin.take();
        let stderr_thread = child.stderr.take().map(|stderr| {
            let secrets = spec.secrets.clone();
            thread::spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines() {
                    match line {
                        Ok(line) => eprintln!("[ffmpeg] {}", redact_text(&line, &secrets)),
                        Err(_) => break,
                    }
                }
            })
        });
        Ok(Box::new(ChildProcess {
            child,
            stdin,
            stderr_thread,
        }))
    }
}

struct ChildProcess {
    child: Child,
    stdin: Option<ChildStdin>,
    stderr_thread: Option<thread::JoinHandle<()>>,
}

impl EncoderProcess for ChildProcess {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        match self.stdin.as_mut() {
            Some(stdin) => stdin.write_all(data),
            None => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "encoder stdin is closed",
            )),
        }
    }

    fn try_wait(&mut self) -> io::Result<Option<ProcessExit>> {
        self.child.try_wait().map(|status| {
            status.map(|status| ProcessExit {
                code: status.code(),
                success: status.success(),
            })
        })
    }

    fn kill(&mut self) -> io::Result<()> {
        self.child.kill()
    }

    fn wait(&mut self) -> io::Result<ProcessExit> {
        self.child.wait().map(|status| ProcessExit {
            code: status.code(),
            success: status.success(),
        })
    }

    fn close_stdin(&mut self) {
        self.stdin.take();
    }
}

impl Drop for ChildProcess {
    fn drop(&mut self) {
        self.stdin.take();
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if let Some(handle) = self.stderr_thread.take() {
            let _ = handle.join();
        }
    }
}

/// Exponential reconnect delay policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconnectBackoff {
    initial_ms: u64,
    max_ms: u64,
    healthy_ms: u64,
    attempt: u32,
}

impl ReconnectBackoff {
    pub fn new(initial_ms: u64, max_ms: u64, healthy_ms: u64) -> Self {
        let initial_ms = initial_ms.max(1);
        let max_ms = max_ms.max(initial_ms);
        Self {
            initial_ms,
            max_ms,
            healthy_ms,
            attempt: 0,
        }
    }

    /// Next delay, doubling each consecutive failure up to `max_ms`.
    pub fn next_delay_ms(&mut self) -> u64 {
        let shift = self.attempt.min(62);
        let delay = self
            .initial_ms
            .saturating_mul(1u64 << shift)
            .min(self.max_ms);
        self.attempt = self.attempt.saturating_add(1);
        delay
    }

    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    pub fn healthy_ms(&self) -> u64 {
        self.healthy_ms
    }

    /// Reset after a connection stayed healthy for `healthy_ms`.
    pub fn reset(&mut self) {
        self.attempt = 0;
    }
}

impl Default for ReconnectBackoff {
    fn default() -> Self {
        Self::new(1_000, 30_000, 5_000)
    }
}

/// Counters exposed by the supervisor for status displays/tests.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SupervisorStats {
    pub frames_written: u64,
    pub frames_dropped: u64,
    pub spawn_attempts: u64,
    pub spawn_failures: u64,
    pub reconnects: u64,
    pub encoder_exits: u64,
}

/// Result of offering one live frame to the supervisor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameResult {
    Written,
    /// Live frame was dropped; the next spawn attempt happens at `retry_at_ms`
    /// (in the monotonic millisecond clock supplied by the caller).
    Dropped {
        retry_at_ms: u64,
    },
}

/// Owns the FFmpeg process and reconnects with exponential backoff.
pub struct FfmpegSupervisor {
    spawner: Arc<dyn ProcessSpawner>,
    spec: FfmpegSpec,
    process: Option<Box<dyn EncoderProcess>>,
    process_started_ms: u64,
    health_credited: bool,
    backoff: ReconnectBackoff,
    next_retry_ms: u64,
    spawned_once: bool,
    shutdown_timeout: Duration,
    stats: SupervisorStats,
}

impl FfmpegSupervisor {
    pub fn new(spec: FfmpegSpec) -> Self {
        Self::with_spawner(spec, Arc::new(CommandSpawner))
    }

    pub fn with_spawner(spec: FfmpegSpec, spawner: Arc<dyn ProcessSpawner>) -> Self {
        Self::with_backoff(spec, spawner, ReconnectBackoff::default())
    }

    pub fn with_backoff(
        spec: FfmpegSpec,
        spawner: Arc<dyn ProcessSpawner>,
        backoff: ReconnectBackoff,
    ) -> Self {
        Self {
            spawner,
            spec,
            process: None,
            process_started_ms: 0,
            health_credited: false,
            backoff,
            next_retry_ms: 0,
            spawned_once: false,
            shutdown_timeout: DEFAULT_SHUTDOWN_TIMEOUT,
            stats: SupervisorStats::default(),
        }
    }

    pub fn spec(&self) -> &FfmpegSpec {
        &self.spec
    }

    pub fn stats(&self) -> SupervisorStats {
        self.stats
    }

    pub fn is_connected(&self) -> bool {
        self.process.is_some()
    }

    /// Offer one raw RGBA frame at monotonic time `now_ms`.
    ///
    /// If the encoder is down and still inside its backoff window the frame is
    /// dropped and `Dropped { retry_at_ms }` is returned. Failed pipes and
    /// unexpected exits schedule a reconnect instead of blocking the
    /// broadcast clock.
    pub fn push_frame(&mut self, frame: &[u8], now_ms: u64) -> Result<FrameResult, OutputError> {
        if frame.len() != self.spec.frame_bytes {
            return Err(OutputError::FrameSize {
                expected: self.spec.frame_bytes,
                actual: frame.len(),
            });
        }

        if let Some(process) = self.process.as_mut() {
            match process.try_wait() {
                Ok(Some(_exit)) => {
                    self.process = None;
                    self.stats.encoder_exits += 1;
                    self.schedule_retry(now_ms);
                    self.stats.frames_dropped += 1;
                    return Ok(FrameResult::Dropped {
                        retry_at_ms: self.next_retry_ms,
                    });
                }
                Ok(None) => {
                    if process.write_all(frame).is_err() {
                        self.drop_broken_process();
                        self.schedule_retry(now_ms);
                        self.stats.frames_dropped += 1;
                        return Ok(FrameResult::Dropped {
                            retry_at_ms: self.next_retry_ms,
                        });
                    }
                    self.stats.frames_written += 1;
                    self.credit_health(now_ms);
                    return Ok(FrameResult::Written);
                }
                Err(_) => {
                    self.drop_broken_process();
                    self.schedule_retry(now_ms);
                    self.stats.frames_dropped += 1;
                    return Ok(FrameResult::Dropped {
                        retry_at_ms: self.next_retry_ms,
                    });
                }
            }
        }

        if now_ms < self.next_retry_ms {
            self.stats.frames_dropped += 1;
            return Ok(FrameResult::Dropped {
                retry_at_ms: self.next_retry_ms,
            });
        }

        self.stats.spawn_attempts += 1;
        match self.spawner.spawn(&self.spec) {
            Ok(mut process) => {
                if self.spawned_once {
                    self.stats.reconnects += 1;
                }
                self.spawned_once = true;
                match process.write_all(frame) {
                    Ok(()) => {
                        self.process = Some(process);
                        self.process_started_ms = now_ms;
                        self.health_credited = false;
                        self.next_retry_ms = now_ms;
                        self.stats.frames_written += 1;
                        Ok(FrameResult::Written)
                    }
                    Err(_) => {
                        drop(process);
                        self.stats.encoder_exits += 1;
                        self.schedule_retry(now_ms);
                        self.stats.frames_dropped += 1;
                        Ok(FrameResult::Dropped {
                            retry_at_ms: self.next_retry_ms,
                        })
                    }
                }
            }
            Err(_) => {
                self.stats.spawn_failures += 1;
                self.schedule_retry(now_ms);
                self.stats.frames_dropped += 1;
                Ok(FrameResult::Dropped {
                    retry_at_ms: self.next_retry_ms,
                })
            }
        }
    }

    fn schedule_retry(&mut self, now_ms: u64) {
        let delay = self.backoff.next_delay_ms();
        self.next_retry_ms = now_ms.saturating_add(delay);
    }

    fn credit_health(&mut self, now_ms: u64) {
        if !self.health_credited
            && now_ms.saturating_sub(self.process_started_ms) >= self.backoff.healthy_ms()
        {
            self.backoff.reset();
            self.health_credited = true;
        }
    }

    fn drop_broken_process(&mut self) {
        if let Some(mut process) = self.process.take() {
            process.close_stdin();
            let _ = process.kill();
            let _ = process.wait();
        }
        self.stats.encoder_exits += 1;
    }

    /// Close encoder stdin and wait up to `shutdown_timeout` for FFmpeg to
    /// finish cleanly; kill it if it does not exit in time.
    pub fn shutdown(&mut self) -> Result<(), OutputError> {
        let Some(mut process) = self.process.take() else {
            return Ok(());
        };
        process.close_stdin();
        let deadline = Instant::now() + self.shutdown_timeout;
        loop {
            match process.try_wait() {
                Ok(Some(_)) => return Ok(()),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = process.kill();
                        let _ = process.wait();
                        return Err(OutputError::Stop(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "encoder did not exit after stdin closed",
                        )));
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(err) => {
                    let _ = process.kill();
                    let _ = process.wait();
                    return Err(OutputError::Stop(err));
                }
            }
        }
    }
}

impl Drop for FfmpegSupervisor {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, VecDeque};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "telefact-ffmpeg-{name}-{}-{nanos}",
            std::process::id()
        ))
    }

    fn rtmp_settings() -> BroadcastSettings {
        BroadcastSettings {
            stream_key_env: "TELEFACT_TEST_KEY".to_owned(),
            rtmp_url_env: "TELEFACT_TEST_URL".to_owned(),
            ..BroadcastSettings::default()
        }
    }

    fn lookup<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        let map: BTreeMap<&str, &str> = pairs.iter().copied().collect();
        move |name: &str| map.get(name).map(|value| (*value).to_owned())
    }

    fn has_pair(args: &[String], first: &str, second: &str) -> bool {
        args.windows(2)
            .any(|pair| pair[0] == first && pair[1] == second)
    }

    fn has_arg(args: &[String], arg: &str) -> bool {
        args.iter().any(|item| item == arg)
    }

    #[test]
    fn rtmp_target_resolves_from_env_names_without_leaking_values() {
        let settings = rtmp_settings();
        let good = lookup(&[
            ("TELEFACT_TEST_URL", "rtmp://ingest.example/live2/"),
            ("TELEFACT_TEST_KEY", "key-abc"),
        ]);
        let target = OutputTarget::from_lookup(&settings, good).unwrap();
        assert!(target.is_rtmp());
        assert_eq!(target.output_url(), "rtmp://ingest.example/live2/key-abc");
        assert!(!format!("{target:?}").contains("key-abc"));
        assert!(!target.label().contains("key-abc"));
        assert_eq!(
            target.label(),
            "rtmp:rtmp://ingest.example/live2/<redacted>"
        );

        let missing_url = OutputTarget::from_lookup(&settings, lookup(&[])).unwrap_err();
        assert!(
            matches!(missing_url, OutputError::MissingEnv(name) if name == "TELEFACT_TEST_URL")
        );

        let missing_key = OutputTarget::from_lookup(
            &settings,
            lookup(&[("TELEFACT_TEST_URL", "rtmp://ingest.example/live2")]),
        )
        .unwrap_err();
        assert!(
            matches!(missing_key, OutputError::MissingEnv(name) if name == "TELEFACT_TEST_KEY")
        );

        let bad_url = OutputTarget::from_lookup(
            &settings,
            lookup(&[
                ("TELEFACT_TEST_URL", "https://not-rtmp.example"),
                ("TELEFACT_TEST_KEY", "key-abc"),
            ]),
        )
        .unwrap_err();
        assert!(matches!(bad_url, OutputError::InvalidRtmpUrl));
        assert!(!bad_url.to_string().contains("key-abc"));

        let bad_key = OutputTarget::from_lookup(
            &settings,
            lookup(&[
                ("TELEFACT_TEST_URL", "rtmp://ingest.example/live2"),
                ("TELEFACT_TEST_KEY", "secret with space"),
            ]),
        )
        .unwrap_err();
        assert!(matches!(bad_key, OutputError::InvalidStreamKey));
        assert!(!bad_key.to_string().contains("secret with space"));
    }

    #[test]
    fn optional_env_resolution_distinguishes_absent_partial_and_complete() {
        let settings = rtmp_settings();
        assert_eq!(
            OutputTarget::from_lookup_optional(&settings, lookup(&[])).unwrap(),
            None
        );
        let blank_key = OutputTarget::from_lookup_optional(
            &settings,
            lookup(&[
                ("TELEFACT_TEST_URL", "rtmp://ingest.example/live2"),
                ("TELEFACT_TEST_KEY", "  "),
            ]),
        )
        .unwrap_err();
        assert!(matches!(blank_key, OutputError::MissingEnv(name) if name == "TELEFACT_TEST_KEY"));
        let partial = OutputTarget::from_lookup_optional(
            &settings,
            lookup(&[("TELEFACT_TEST_URL", "rtmp://ingest.example/live2")]),
        )
        .unwrap_err();
        assert!(matches!(partial, OutputError::MissingEnv(name) if name == "TELEFACT_TEST_KEY"));

        let complete = OutputTarget::from_lookup_optional(
            &settings,
            lookup(&[
                ("TELEFACT_TEST_URL", "rtmp://ingest.example/live2"),
                ("TELEFACT_TEST_KEY", "key-abc"),
            ]),
        )
        .unwrap()
        .unwrap();
        assert_eq!(complete.output_url(), "rtmp://ingest.example/live2/key-abc");

        let invalid = OutputTarget::from_lookup_optional(
            &settings,
            lookup(&[
                ("TELEFACT_TEST_URL", "http://not-rtmp"),
                ("TELEFACT_TEST_KEY", "key-abc"),
            ]),
        )
        .unwrap_err();
        assert!(matches!(invalid, OutputError::InvalidRtmpUrl));
    }

    #[test]
    fn file_target_command_has_rawvideo_h264_and_no_audio() {
        let settings = BroadcastSettings::default();
        let out = temp_path("recording.mp4");
        let target = OutputTarget::File(out.clone());
        let spec = FfmpegSpec::build(&settings, &target, None).unwrap();

        assert_eq!(spec.program(), "ffmpeg");
        assert_eq!(spec.width(), 1260);
        assert_eq!(spec.height(), 972);
        assert_eq!(spec.fps(), 25);
        assert_eq!(spec.frame_bytes(), 1260 * 972 * 4);
        assert_eq!(spec.output_label(), format!("file:{}", out.display()));

        let args = spec.args();
        assert_eq!(args[0], "-y");
        assert!(has_pair(args, "-f", "rawvideo"));
        assert!(has_pair(args, "-pixel_format", "rgba"));
        assert!(has_pair(args, "-video_size", "1260x972"));
        assert!(has_pair(args, "-framerate", "25"));
        assert!(has_pair(args, "-i", "pipe:0"));
        assert!(has_pair(args, "-map", "0:v:0"));
        assert!(has_pair(args, "-c:v", "libx264"));
        assert!(has_pair(args, "-pix_fmt", "yuv420p"));
        assert!(has_pair(args, "-b:v", "2500k"));
        assert!(has_pair(args, "-g", "50"));
        assert!(has_pair(args, "-keyint_min", "50"));
        assert!(has_pair(args, "-sc_threshold", "0"));
        assert!(has_arg(args, "-an"));
        assert!(!has_arg(args, "-c:a"));
        assert!(!has_arg(args, "-shortest"));
        assert!(!has_pair(args, "-f", "flv"));
        assert_eq!(args.last().unwrap(), &out.to_string_lossy());
        assert_eq!(spec.redacted_args(), args.to_vec());
    }

    #[test]
    fn playlist_adds_looped_concat_input_and_aac_48k_stereo() {
        let settings = BroadcastSettings::default();
        let target = OutputTarget::File(temp_path("music.mp4"));
        let playlist = Path::new("music-list.txt");
        let spec = FfmpegSpec::build(&settings, &target, Some(playlist)).unwrap();
        let args = spec.args();
        assert!(has_arg(args, "-re"));
        assert!(has_pair(args, "-stream_loop", "-1"));
        assert!(has_pair(args, "-f", "concat"));
        assert!(has_pair(args, "-safe", "0"));
        assert!(has_pair(args, "-i", "music-list.txt"));
        assert!(has_pair(args, "-map", "1:a:0"));
        assert!(has_pair(args, "-c:a", "aac"));
        assert!(has_pair(args, "-b:a", "128k"));
        assert!(has_pair(args, "-ar", "48000"));
        assert!(has_pair(args, "-ac", "2"));
        assert!(has_arg(args, "-shortest"));
        assert!(has_arg(args, "-shortest_buf_duration"));
        assert!(has_pair(args, "-shortest_buf_duration", "0"));
        assert!(!has_arg(args, "-an"));
        // `-shortest` sits before the output path so FFmpeg stops when stdin
        // closes instead of looping audio forever, and the zero shortest
        // buffer keeps the sidecar draining slow/live rawvideo frames.
        assert_eq!(args[args.len() - 2], "-shortest");
        // Real-time pacing precedes the looping concat input.
        let re_index = args.iter().position(|arg| arg == "-re").unwrap();
        let loop_index = args.iter().position(|arg| arg == "-stream_loop").unwrap();
        let concat_index = args.iter().position(|arg| arg == "concat").unwrap();
        assert!(re_index < loop_index && loop_index < concat_index);

        // Without loop_music the concat input plays once.
        let once = BroadcastSettings {
            loop_music: false,
            ..BroadcastSettings::default()
        };
        let once_spec = FfmpegSpec::build(&once, &target, Some(playlist)).unwrap();
        assert!(!has_arg(once_spec.args(), "-stream_loop"));
        assert!(has_pair(once_spec.args(), "-i", "music-list.txt"));
        assert!(has_arg(once_spec.args(), "-re"));
    }

    #[test]
    fn rtmp_command_uses_flv_and_redacts_key_in_debug_and_errors() {
        let settings = rtmp_settings();
        let target = OutputTarget::from_lookup(
            &settings,
            lookup(&[
                ("TELEFACT_TEST_URL", "rtmp://ingest.example/live2"),
                ("TELEFACT_TEST_KEY", "super-secret-key-123"),
            ]),
        )
        .unwrap();
        let spec = FfmpegSpec::build(&settings, &target, None).unwrap();

        let args = spec.args();
        assert!(!has_arg(args, "-y"));
        assert_eq!(
            &args[args.len() - 3..],
            &[
                "-f".to_owned(),
                "flv".to_owned(),
                "rtmp://ingest.example/live2/super-secret-key-123".to_owned()
            ]
        );

        let debug = format!("{spec:?}");
        assert!(!debug.contains("super-secret-key-123"), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        let redacted = spec.redacted_args();
        assert!(redacted
            .iter()
            .all(|arg| !arg.contains("super-secret-key-123")));
        assert_eq!(redacted.last().unwrap(), "<redacted>");

        let stderr = "Error opening output rtmp://ingest.example/live2/super-secret-key-123: Broken pipe\nkey=super-secret-key-123";
        let cleaned = redact_text(stderr, &spec.secrets);
        assert!(!cleaned.contains("super-secret-key-123"));
        assert!(!cleaned.contains("rtmp://ingest.example/live2/super-secret-key-123"));
        assert_eq!(
            cleaned,
            "Error opening output <redacted>: Broken pipe\nkey=<redacted>"
        );
    }

    #[test]
    fn invalid_video_settings_are_rejected() {
        let target = OutputTarget::File(temp_path("out.mp4"));
        let settings = BroadcastSettings {
            fps: 0,
            ..BroadcastSettings::default()
        };
        assert!(matches!(
            FfmpegSpec::build(&settings, &target, None),
            Err(OutputError::InvalidSettings(_))
        ));
        let settings = BroadcastSettings {
            width: 0,
            ..BroadcastSettings::default()
        };
        assert!(matches!(
            FfmpegSpec::build(&settings, &target, None),
            Err(OutputError::InvalidSettings(_))
        ));
        let settings = BroadcastSettings {
            video_bitrate: "  ".to_owned(),
            ..BroadcastSettings::default()
        };
        assert!(matches!(
            FfmpegSpec::build(&settings, &target, None),
            Err(OutputError::InvalidSettings(_))
        ));
        let settings = BroadcastSettings {
            ffmpeg_path: String::new(),
            ..BroadcastSettings::default()
        };
        assert!(matches!(
            FfmpegSpec::build(&settings, &target, None),
            Err(OutputError::InvalidSettings(_))
        ));
    }

    #[test]
    fn backoff_doubles_caps_and_resets() {
        let mut backoff = ReconnectBackoff::new(1_000, 5_000, 3_000);
        assert_eq!(backoff.next_delay_ms(), 1_000);
        assert_eq!(backoff.next_delay_ms(), 2_000);
        assert_eq!(backoff.next_delay_ms(), 4_000);
        assert_eq!(backoff.next_delay_ms(), 5_000);
        assert_eq!(backoff.next_delay_ms(), 5_000);
        assert_eq!(backoff.attempt(), 5);
        backoff.reset();
        assert_eq!(backoff.next_delay_ms(), 1_000);
    }

    #[derive(Clone, Copy)]
    enum FakePlan {
        FailSpawn,
        StuckOnClose,
        Process {
            fail_write_on: Option<usize>,
            exit_before_write_on: Option<usize>,
            exit_after_writes: Option<usize>,
        },
    }

    impl FakePlan {
        fn healthy() -> Self {
            Self::Process {
                fail_write_on: None,
                exit_before_write_on: None,
                exit_after_writes: None,
            }
        }

        fn fail_write_on(write: usize) -> Self {
            Self::Process {
                fail_write_on: Some(write),
                exit_before_write_on: None,
                exit_after_writes: None,
            }
        }

        fn exit_after_writes(writes: usize) -> Self {
            Self::Process {
                fail_write_on: None,
                exit_before_write_on: None,
                exit_after_writes: Some(writes),
            }
        }
    }

    struct FakeProcessState {
        writes: usize,
        alive: bool,
        stdin_closed: bool,
        killed: bool,
    }

    struct FakeSpawner {
        plans: Mutex<VecDeque<FakePlan>>,
        states: Mutex<Vec<Arc<Mutex<FakeProcessState>>>>,
        spawn_calls: AtomicUsize,
    }

    impl FakeSpawner {
        fn new(plans: Vec<FakePlan>) -> Self {
            Self {
                plans: Mutex::new(plans.into()),
                states: Mutex::new(Vec::new()),
                spawn_calls: AtomicUsize::new(0),
            }
        }

        fn state(&self, index: usize) -> Arc<Mutex<FakeProcessState>> {
            self.states.lock().unwrap()[index].clone()
        }
    }

    impl ProcessSpawner for FakeSpawner {
        fn spawn(&self, _spec: &FfmpegSpec) -> Result<Box<dyn EncoderProcess>, OutputError> {
            self.spawn_calls.fetch_add(1, Ordering::SeqCst);
            let plan = self
                .plans
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(FakePlan::healthy());
            match plan {
                FakePlan::FailSpawn => Err(OutputError::Spawn {
                    program: "fake-ffmpeg".to_owned(),
                    source: io::Error::new(io::ErrorKind::NotFound, "fake spawn failure"),
                }),
                other => {
                    let state = Arc::new(Mutex::new(FakeProcessState {
                        writes: 0,
                        alive: true,
                        stdin_closed: false,
                        killed: false,
                    }));
                    self.states.lock().unwrap().push(state.clone());
                    Ok(Box::new(FakeProcess { state, plan: other }))
                }
            }
        }
    }

    struct FakeProcess {
        state: Arc<Mutex<FakeProcessState>>,
        plan: FakePlan,
    }

    impl EncoderProcess for FakeProcess {
        fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
            let mut state = self.state.lock().unwrap();
            if !state.alive || data.is_empty() {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "fake pipe"));
            }
            let next_write = state.writes + 1;
            if let FakePlan::Process {
                fail_write_on,
                exit_before_write_on,
                exit_after_writes,
            } = self.plan
            {
                if fail_write_on == Some(next_write) {
                    state.alive = false;
                    return Err(io::Error::new(io::ErrorKind::BrokenPipe, "fake write"));
                }
                if exit_before_write_on == Some(next_write) {
                    state.alive = false;
                    return Err(io::Error::new(io::ErrorKind::BrokenPipe, "fake exit"));
                }
                state.writes = next_write;
                if exit_after_writes == Some(next_write) {
                    // Process exits cleanly/unexpectedly between frames without
                    // this write failing, so the next push sees try_wait() = Some.
                    state.alive = false;
                }
                return Ok(());
            }
            state.writes = next_write;
            Ok(())
        }

        fn try_wait(&mut self) -> io::Result<Option<ProcessExit>> {
            let state = self.state.lock().unwrap();
            Ok(if state.alive {
                None
            } else {
                Some(ProcessExit {
                    code: Some(1),
                    success: false,
                })
            })
        }

        fn kill(&mut self) -> io::Result<()> {
            let mut state = self.state.lock().unwrap();
            state.alive = false;
            state.killed = true;
            Ok(())
        }

        fn wait(&mut self) -> io::Result<ProcessExit> {
            let mut state = self.state.lock().unwrap();
            state.alive = false;
            Ok(ProcessExit {
                code: Some(0),
                success: true,
            })
        }

        fn close_stdin(&mut self) {
            let mut state = self.state.lock().unwrap();
            state.stdin_closed = true;
            if !matches!(self.plan, FakePlan::StuckOnClose) {
                state.alive = false;
            }
        }
    }

    fn fake_spec() -> FfmpegSpec {
        let settings = BroadcastSettings::default();
        FfmpegSpec::build(&settings, &OutputTarget::File(temp_path("fake.mp4")), None).unwrap()
    }

    fn small_frame() -> Vec<u8> {
        vec![0u8; fake_spec().frame_bytes()]
    }

    #[test]
    fn supervisor_rejects_wrong_frame_size() {
        let spawner = Arc::new(FakeSpawner::new(Vec::new()));
        let mut supervisor = FfmpegSupervisor::with_spawner(fake_spec(), spawner.clone());
        let err = supervisor.push_frame(&[0u8; 4], 0).unwrap_err();
        assert!(matches!(err, OutputError::FrameSize { actual: 4, .. }));
        assert_eq!(spawner.spawn_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn supervisor_writes_frames_through_one_process() {
        let spawner = Arc::new(FakeSpawner::new(vec![FakePlan::healthy()]));
        let mut supervisor = FfmpegSupervisor::with_spawner(fake_spec(), spawner.clone());
        let frame = small_frame();
        for time in [0u64, 40, 80] {
            assert_eq!(
                supervisor.push_frame(&frame, time).unwrap(),
                FrameResult::Written
            );
        }
        assert_eq!(spawner.spawn_calls.load(Ordering::SeqCst), 1);
        assert_eq!(spawner.state(0).lock().unwrap().writes, 3);
        assert_eq!(supervisor.stats().frames_written, 3);
        assert_eq!(supervisor.stats().spawn_attempts, 1);
        assert!(supervisor.is_connected());
        supervisor.shutdown().unwrap();
        assert!(!supervisor.is_connected());
    }

    #[test]
    fn supervisor_kills_encoder_that_does_not_exit_after_stdin_close() {
        let spawner = Arc::new(FakeSpawner::new(vec![FakePlan::StuckOnClose]));
        let mut supervisor = FfmpegSupervisor::with_spawner(fake_spec(), spawner.clone());
        supervisor.shutdown_timeout = Duration::from_millis(40);
        let frame = small_frame();
        assert_eq!(
            supervisor.push_frame(&frame, 0).unwrap(),
            FrameResult::Written
        );

        let err = supervisor.shutdown().unwrap_err();
        assert!(
            matches!(err, OutputError::Stop(ref io_err) if io_err.kind() == io::ErrorKind::TimedOut)
        );
        assert!(!supervisor.is_connected());
        let state = spawner.state(0);
        let state = state.lock().unwrap();
        assert!(state.stdin_closed);
        assert!(state.killed);
        assert!(!state.alive);
    }

    #[test]
    fn supervisor_reconnects_with_backoff_after_write_failure() {
        let spawner = Arc::new(FakeSpawner::new(vec![
            FakePlan::fail_write_on(3),
            FakePlan::healthy(),
        ]));
        let mut supervisor = FfmpegSupervisor::with_spawner(fake_spec(), spawner.clone());
        let frame = small_frame();

        assert_eq!(
            supervisor.push_frame(&frame, 0).unwrap(),
            FrameResult::Written
        );
        assert_eq!(
            supervisor.push_frame(&frame, 40).unwrap(),
            FrameResult::Written
        );
        // Write 3 fails: process is dropped and retry is scheduled for 1080ms.
        assert_eq!(
            supervisor.push_frame(&frame, 80).unwrap(),
            FrameResult::Dropped { retry_at_ms: 1_080 }
        );
        assert!(!supervisor.is_connected());
        assert_eq!(spawner.spawn_calls.load(Ordering::SeqCst), 1);

        // While waiting, frames are dropped and no spawn is attempted.
        assert_eq!(
            supervisor.push_frame(&frame, 500).unwrap(),
            FrameResult::Dropped { retry_at_ms: 1_080 }
        );
        assert_eq!(spawner.spawn_calls.load(Ordering::SeqCst), 1);

        // At the retry deadline, the second process spawns and receives the frame.
        assert_eq!(
            supervisor.push_frame(&frame, 1_080).unwrap(),
            FrameResult::Written
        );
        assert_eq!(spawner.spawn_calls.load(Ordering::SeqCst), 2);
        assert!(supervisor.is_connected());
        assert!(spawner.state(0).lock().unwrap().killed);
        let stats = supervisor.stats();
        assert_eq!(stats.frames_written, 3);
        assert_eq!(stats.frames_dropped, 2);
        assert_eq!(stats.spawn_attempts, 2);
        assert_eq!(stats.reconnects, 1);
        assert_eq!(stats.encoder_exits, 1);
    }

    #[test]
    fn supervisor_detects_unexpected_process_exit_and_reconnects() {
        let spawner = Arc::new(FakeSpawner::new(vec![
            FakePlan::exit_after_writes(2),
            FakePlan::healthy(),
        ]));
        let mut supervisor = FfmpegSupervisor::with_spawner(fake_spec(), spawner.clone());
        let frame = small_frame();
        assert_eq!(
            supervisor.push_frame(&frame, 0).unwrap(),
            FrameResult::Written
        );
        assert_eq!(
            supervisor.push_frame(&frame, 40).unwrap(),
            FrameResult::Written
        );
        // The fake process exits after write 2; the next push notices the exit
        // via try_wait before writing and schedules a reconnect.
        assert_eq!(
            supervisor.push_frame(&frame, 80).unwrap(),
            FrameResult::Dropped { retry_at_ms: 1_080 }
        );
        assert_eq!(spawner.spawn_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            supervisor.push_frame(&frame, 1_080).unwrap(),
            FrameResult::Written
        );
        assert_eq!(spawner.spawn_calls.load(Ordering::SeqCst), 2);
        assert_eq!(supervisor.stats().reconnects, 1);
        assert_eq!(supervisor.stats().encoder_exits, 1);
        assert_eq!(supervisor.stats().frames_dropped, 1);
    }

    #[test]
    fn supervisor_backoff_grows_while_spawns_fail() {
        let spawner = Arc::new(FakeSpawner::new(vec![
            FakePlan::FailSpawn,
            FakePlan::FailSpawn,
            FakePlan::FailSpawn,
            FakePlan::healthy(),
        ]));
        let mut supervisor = FfmpegSupervisor::with_spawner(fake_spec(), spawner.clone());
        let frame = small_frame();

        assert_eq!(
            supervisor.push_frame(&frame, 0).unwrap(),
            FrameResult::Dropped { retry_at_ms: 1_000 }
        );
        assert_eq!(
            supervisor.push_frame(&frame, 999).unwrap(),
            FrameResult::Dropped { retry_at_ms: 1_000 }
        );
        assert_eq!(spawner.spawn_calls.load(Ordering::SeqCst), 1);

        assert_eq!(
            supervisor.push_frame(&frame, 1_000).unwrap(),
            FrameResult::Dropped { retry_at_ms: 3_000 }
        );
        assert_eq!(
            supervisor.push_frame(&frame, 3_000).unwrap(),
            FrameResult::Dropped { retry_at_ms: 7_000 }
        );
        assert_eq!(
            supervisor.push_frame(&frame, 6_999).unwrap(),
            FrameResult::Dropped { retry_at_ms: 7_000 }
        );
        assert_eq!(
            supervisor.push_frame(&frame, 7_000).unwrap(),
            FrameResult::Written
        );

        let stats = supervisor.stats();
        assert_eq!(stats.spawn_attempts, 4);
        assert_eq!(stats.spawn_failures, 3);
        assert_eq!(stats.frames_written, 1);
        assert_eq!(stats.frames_dropped, 5);
        assert_eq!(stats.reconnects, 0);
    }

    #[test]
    fn healthy_runtime_resets_backoff_before_next_failure() {
        let spawner = Arc::new(FakeSpawner::new(vec![
            FakePlan::FailSpawn,
            FakePlan::fail_write_on(1),
            FakePlan::fail_write_on(3),
            FakePlan::healthy(),
        ]));
        let backoff = ReconnectBackoff::new(1_000, 30_000, 5_000);
        let mut supervisor = FfmpegSupervisor::with_backoff(fake_spec(), spawner.clone(), backoff);
        let frame = small_frame();

        assert_eq!(
            supervisor.push_frame(&frame, 0).unwrap(),
            FrameResult::Dropped { retry_at_ms: 1_000 }
        );
        // Spawn 2 connects at 1000ms but fails its first write; attempt count
        // has grown to 2, so the next delay is 2000ms.
        assert_eq!(
            supervisor.push_frame(&frame, 1_000).unwrap(),
            FrameResult::Dropped { retry_at_ms: 3_000 }
        );
        // Spawn 3 connects at 3000ms and stays healthy past 5000ms.
        assert_eq!(
            supervisor.push_frame(&frame, 3_000).unwrap(),
            FrameResult::Written
        );
        assert_eq!(
            supervisor.push_frame(&frame, 8_000).unwrap(),
            FrameResult::Written
        );
        // Third write at 8100ms fails after health reset: delay is back to 1000ms.
        assert_eq!(
            supervisor.push_frame(&frame, 8_100).unwrap(),
            FrameResult::Dropped { retry_at_ms: 9_100 }
        );
        assert_eq!(
            supervisor.push_frame(&frame, 9_100).unwrap(),
            FrameResult::Written
        );
        assert_eq!(spawner.spawn_calls.load(Ordering::SeqCst), 4);
        assert_eq!(supervisor.stats().reconnects, 2);
    }
}
