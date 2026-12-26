//! Headless Telefact broadcast runner.
//!
//! Loads the JSON config, refreshes due RSS feeds into the timestamped cache,
//! renders the frame-accurate rotation and pipes RGBA frames to FFmpeg for a
//! local recording or an RTMP stream.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use telefact_broadcast::{
    BroadcastRunner, BroadcastRuntime, HttpFeedFetcher, OutputTarget, RunnerOptions,
};
use telefact_core::timing::unix_nanos_now;
use telefact_core::ConfigSettings;

const USAGE: &str = "\
Telefact headless broadcast runner

USAGE:
  telefact-broadcast [OPTIONS]

OPTIONS:
  --config <path>       JSON config file (default: discover config.json, else defaults)
  --cache <path>        Timestamped feed cache path (default: feed-cache.json)
  --record <path>       Encode to a local file (repeat/combine with --rtmp to both)
  --rtmp                Stream via RTMP using the env vars named in broadcast settings
  --music-dir <path>    Override broadcast.music_dir
  --ffmpeg <path>       Override broadcast.ffmpeg_path
  --frames <n>          Stop cleanly after n frames (useful for smoke tests)
  -h, --help            Show this help

Output selection: with no target flags, broadcast.record_file (if set) and fully
configured RTMP env vars are both used. --record and/or --rtmp override config
selection; pass both to record and stream at the same time. RTMP credentials are
read only from the configured environment variables; stream keys are never stored
in config or printed to logs.
";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct CliArgs {
    config: Option<PathBuf>,
    cache: Option<PathBuf>,
    record: Option<PathBuf>,
    rtmp: bool,
    music_dir: Option<PathBuf>,
    ffmpeg: Option<PathBuf>,
    frames: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ParsedArgs {
    Help,
    Run(CliArgs),
}

fn parse_args<I>(args: I) -> Result<ParsedArgs, String>
where
    I: IntoIterator<Item = String>,
{
    let mut args = args.into_iter().peekable();
    let mut cli = CliArgs::default();
    while let Some(arg) = args.next() {
        let (flag, inline_value) = match arg.split_once('=') {
            Some((flag, value)) => (flag.to_owned(), Some(value.to_owned())),
            None => (arg, None),
        };
        match flag.as_str() {
            "-h" | "--help" => {
                if inline_value.is_some() {
                    return Err("--help does not take a value".to_owned());
                }
                return Ok(ParsedArgs::Help);
            }
            "--rtmp" => {
                if inline_value.is_some() {
                    return Err("--rtmp does not take a value".to_owned());
                }
                cli.rtmp = true;
            }
            "--config" | "--cache" | "--record" | "--music-dir" | "--ffmpeg" | "--frames" => {
                let value = match inline_value {
                    Some(value) => value,
                    None => args
                        .next()
                        .ok_or_else(|| format!("{flag} requires a value"))?,
                };
                if value.is_empty() {
                    return Err(format!("{flag} requires a non-empty value"));
                }
                match flag.as_str() {
                    "--config" => cli.config = Some(PathBuf::from(value)),
                    "--cache" => cli.cache = Some(PathBuf::from(value)),
                    "--record" => cli.record = Some(PathBuf::from(value)),
                    "--music-dir" => cli.music_dir = Some(PathBuf::from(value)),
                    "--ffmpeg" => cli.ffmpeg = Some(PathBuf::from(value)),
                    "--frames" => {
                        let frames: u64 = value.parse().map_err(|_| {
                            format!("--frames expects a positive whole number, got '{value}'")
                        })?;
                        if frames == 0 {
                            return Err("--frames must be greater than zero".to_owned());
                        }
                        cli.frames = Some(frames);
                    }
                    _ => unreachable!("flag matched above"),
                }
            }
            other => return Err(format!("unknown option '{other}' (try --help)")),
        }
    }

    Ok(ParsedArgs::Run(cli))
}

fn resolve_targets_with_lookup<F>(
    args: &CliArgs,
    settings: &ConfigSettings,
    lookup: F,
) -> Result<Vec<OutputTarget>, String>
where
    F: Fn(&str) -> Option<String>,
{
    let mut targets = Vec::new();
    if args.record.is_none() && !args.rtmp {
        let record_file = settings.broadcast.record_file.trim();
        if !record_file.is_empty() {
            targets.push(OutputTarget::File(PathBuf::from(record_file)));
        }
        match OutputTarget::from_lookup_optional(&settings.broadcast, &lookup) {
            Ok(Some(rtmp)) => targets.push(rtmp),
            Ok(None) => {}
            Err(err) => {
                return Err(format!(
                    "RTMP environment is partially or incorrectly configured: {err}"
                ));
            }
        }
        if targets.is_empty() {
            return Err(
                "no output target configured: set broadcast.record_file, set the configured RTMP environment variables, or pass --record/--rtmp"
                    .to_owned(),
            );
        }
        return Ok(targets);
    }

    if let Some(path) = &args.record {
        targets.push(OutputTarget::File(path.clone()));
    }
    if args.rtmp {
        targets.push(
            OutputTarget::from_lookup(&settings.broadcast, &lookup)
                .map_err(|err| format!("--rtmp requested but {err}"))?,
        );
    }
    Ok(targets)
}

fn resolve_targets(args: &CliArgs, settings: &ConfigSettings) -> Result<Vec<OutputTarget>, String> {
    resolve_targets_with_lookup(args, settings, |name| env::var(name).ok())
}

fn run() -> Result<(), String> {
    let cli = match parse_args(env::args().skip(1))? {
        ParsedArgs::Help => {
            print!("{USAGE}");
            return Ok(());
        }
        ParsedArgs::Run(cli) => cli,
    };

    let config_path = cli.config.clone().or_else(ConfigSettings::find_config_file);
    let mut config = match &config_path {
        Some(path) => ConfigSettings::load_from(path)
            .map_err(|err| format!("failed to load config {}: {err}", path.display()))?,
        None => ConfigSettings::default(),
    };
    if let Some(music_dir) = &cli.music_dir {
        config.broadcast.music_dir = music_dir.to_string_lossy().into_owned();
    }
    if let Some(ffmpeg) = &cli.ffmpeg {
        config.broadcast.ffmpeg_path = ffmpeg.to_string_lossy().into_owned();
    }

    let targets = resolve_targets(&cli, &config)?;
    let cache_path = cli
        .cache
        .clone()
        .unwrap_or_else(|| PathBuf::from("feed-cache.json"));
    let start = unix_nanos_now();
    let runtime = BroadcastRuntime::new(
        config,
        config_path.clone(),
        Some(cache_path.clone()),
        Arc::new(HttpFeedFetcher),
        start,
    )
    .map_err(|err| format!("failed to initialise broadcast runtime: {err}"))?;

    let options = RunnerOptions {
        max_frames: cli.frames,
        ..RunnerOptions::default()
    };
    let mut runner = BroadcastRunner::new(runtime, targets, options)
        .map_err(|err| format!("failed to start encoder: {err}"))?;
    {
        let specs = runner.specs();
        let geometry = format!(
            "{}x{} @ {} fps",
            specs[0].width(),
            specs[0].height(),
            specs[0].fps()
        );
        for spec in specs {
            println!("[broadcast] {} -> {}", geometry, spec.output_label());
        }
    }
    println!("[broadcast] music tracks: {}", runner.music_tracks());
    if let Some(path) = &config_path {
        println!("[broadcast] config: {}", path.display());
    } else {
        println!("[broadcast] config: built-in defaults (no config.json found)");
    }
    println!("[broadcast] cache: {}", cache_path.display());

    let summary = runner
        .run()
        .map_err(|err| format!("broadcast stopped with an error: {err}"))?;
    println!(
        "[broadcast] stopped after {} frames (written {}, dropped {}, reconnects {}, spawn failures {})",
        summary.frames,
        summary.frames_written,
        summary.frames_dropped,
        summary.reconnects,
        summary.spawn_failures
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("[telefact-broadcast] error: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<ParsedArgs, String> {
        parse_args(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn help_returns_help() {
        assert_eq!(parse(&["--help"]).unwrap(), ParsedArgs::Help);
        assert_eq!(parse(&["-h"]).unwrap(), ParsedArgs::Help);
    }

    #[test]
    fn parses_paths_frames_and_flags() {
        let parsed = parse(&[
            "--config",
            "cfg.json",
            "--cache",
            "cache.json",
            "--record",
            "out.mp4",
            "--music-dir",
            "music",
            "--ffmpeg",
            "ffmpeg-custom",
            "--frames",
            "75",
        ])
        .unwrap();
        assert_eq!(
            parsed,
            ParsedArgs::Run(CliArgs {
                config: Some(PathBuf::from("cfg.json")),
                cache: Some(PathBuf::from("cache.json")),
                record: Some(PathBuf::from("out.mp4")),
                rtmp: false,
                music_dir: Some(PathBuf::from("music")),
                ffmpeg: Some(PathBuf::from("ffmpeg-custom")),
                frames: Some(75),
            })
        );
    }

    #[test]
    fn supports_equals_values_and_rtmp() {
        let parsed = parse(&["--config=cfg.json", "--frames=25", "--rtmp"]).unwrap();
        let ParsedArgs::Run(cli) = parsed else {
            panic!("expected run args");
        };
        assert_eq!(cli.config, Some(PathBuf::from("cfg.json")));
        assert_eq!(cli.frames, Some(25));
        assert!(cli.rtmp);
        assert!(cli.record.is_none());
    }

    #[test]
    fn rejects_bad_arguments() {
        assert!(parse(&["--nope"]).is_err());
        assert!(parse(&["--config"]).is_err());
        assert!(parse(&["--config="]).is_err());
        assert!(parse(&["--frames", "0"]).is_err());
        assert!(parse(&["--frames", "abc"]).is_err());
        assert!(parse(&["--rtmp=yes"]).is_err());
    }

    fn lookup_from<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    fn settings_with_env_names() -> ConfigSettings {
        let mut settings = ConfigSettings::default();
        settings.broadcast.rtmp_url_env = "TF_TEST_URL".to_owned();
        settings.broadcast.stream_key_env = "TF_TEST_KEY".to_owned();
        settings
    }

    #[test]
    fn explicit_record_and_rtmp_combine() {
        let settings = settings_with_env_names();
        let cli = CliArgs {
            record: Some(PathBuf::from("both.mp4")),
            rtmp: true,
            ..CliArgs::default()
        };
        let targets = resolve_targets_with_lookup(
            &cli,
            &settings,
            lookup_from(&[
                ("TF_TEST_URL", "rtmp://ingest.example/live2"),
                ("TF_TEST_KEY", "key-both"),
            ]),
        )
        .unwrap();
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0], OutputTarget::File(PathBuf::from("both.mp4")));
        assert!(targets[1].is_rtmp());
        assert_eq!(
            targets[1].output_url(),
            "rtmp://ingest.example/live2/key-both"
        );
    }

    #[test]
    fn config_record_file_and_complete_rtmp_env_both_apply() {
        let mut settings = settings_with_env_names();
        settings.broadcast.record_file = "from-config.mp4".to_owned();
        let cli = CliArgs::default();
        let lookup = lookup_from(&[
            ("TF_TEST_URL", "rtmp://ingest.example/live2"),
            ("TF_TEST_KEY", "key-both"),
        ]);
        let targets = resolve_targets_with_lookup(&cli, &settings, &lookup).unwrap();
        assert_eq!(targets.len(), 2);
        assert_eq!(
            targets[0],
            OutputTarget::File(PathBuf::from("from-config.mp4"))
        );
        assert!(targets[1].is_rtmp());

        // Absent env vars leave recording-only config unchanged.
        let targets = resolve_targets_with_lookup(&cli, &settings, lookup_from(&[])).unwrap();
        assert_eq!(
            targets,
            vec![OutputTarget::File(PathBuf::from("from-config.mp4"))]
        );

        // Partial env configuration is an operator error, not silently ignored.
        let partial = lookup_from(&[("TF_TEST_KEY", "key-only")]);
        let err = resolve_targets_with_lookup(&cli, &settings, &partial).unwrap_err();
        assert!(err.contains("partially or incorrectly configured"), "{err}");
        assert!(err.contains("TF_TEST_URL"), "{err}");
    }

    #[test]
    fn explicit_target_flags_override_config_selection() {
        let mut settings = settings_with_env_names();
        settings.broadcast.record_file = "from-config.mp4".to_owned();
        let lookup = lookup_from(&[
            ("TF_TEST_URL", "rtmp://ingest.example/live2"),
            ("TF_TEST_KEY", "key-both"),
        ]);

        let record_only = CliArgs {
            record: Some(PathBuf::from("from-cli.mp4")),
            ..CliArgs::default()
        };
        assert_eq!(
            resolve_targets_with_lookup(&record_only, &settings, &lookup).unwrap(),
            vec![OutputTarget::File(PathBuf::from("from-cli.mp4"))]
        );

        let rtmp_only = CliArgs {
            rtmp: true,
            ..CliArgs::default()
        };
        let targets = resolve_targets_with_lookup(&rtmp_only, &settings, &lookup).unwrap();
        assert_eq!(targets.len(), 1);
        assert!(targets[0].is_rtmp());

        let missing =
            resolve_targets_with_lookup(&rtmp_only, &settings, lookup_from(&[])).unwrap_err();
        assert!(missing.contains("--rtmp requested"), "{missing}");
        assert!(!missing.contains("key-both"));
    }

    #[test]
    fn no_configured_target_is_an_error() {
        let settings = settings_with_env_names();
        let cli = CliArgs::default();
        let err = resolve_targets_with_lookup(&cli, &settings, lookup_from(&[])).unwrap_err();
        assert!(err.contains("no output target configured"), "{err}");
        assert!(err.contains("--record/--rtmp"), "{err}");

        let targets = resolve_targets_with_lookup(
            &cli,
            &settings,
            lookup_from(&[
                ("TF_TEST_URL", "rtmp://ingest.example/live2"),
                ("TF_TEST_KEY", "key-only"),
            ]),
        )
        .unwrap();
        assert_eq!(targets.len(), 1);
        assert!(targets[0].is_rtmp());
    }
}
