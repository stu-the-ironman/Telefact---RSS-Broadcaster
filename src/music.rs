#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

pub struct MusicManager {
    _stream: rodio::OutputStream,
    sink: rodio::Sink,
    tracks: Vec<PathBuf>,
    current_index: usize,
}

impl MusicManager {
    pub fn new() -> Option<Self> {
        let music_dir = Path::new("assets/music");
        if !music_dir.exists() {
            println!("[MusicManager] assets/music/ not found, skipping music");
            return None;
        }

        let tracks = Self::scan_mp3s(music_dir);
        if tracks.is_empty() {
            println!("[MusicManager] No MP3 files found in assets/music/");
            return None;
        }

        println!("[MusicManager] Found {} tracks", tracks.len());

        match rodio::OutputStream::try_default() {
            Ok((stream, handle)) => {
                let sink = rodio::Sink::try_new(&handle).ok()?;
                Some(Self {
                    _stream: stream,
                    sink,
                    tracks,
                    current_index: 0,
                })
            }
            Err(e) => {
                eprintln!("[MusicManager] Failed to open audio output: {e}");
                None
            }
        }
    }

    pub fn play(&mut self) {
        if self.tracks.is_empty() {
            return;
        }
        self.play_track(self.current_index);
    }

    fn play_track(&mut self, index: usize) {
        if index >= self.tracks.len() {
            return;
        }
        let path = &self.tracks[index];
        println!(
            "[MusicManager] Playing: {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        if let Ok(file) = fs::File::open(path) {
            if let Ok(source) = rodio::Decoder::new(std::io::BufReader::new(file)) {
                self.sink.append(source);
            }
        }
    }

    pub fn next_track(&mut self) {
        self.current_index = (self.current_index + 1) % self.tracks.len();
        self.sink.stop();
        self.play_track(self.current_index);
    }

    pub fn stop(&self) {
        self.sink.stop();
    }

    fn scan_mp3s(dir: &Path) -> Vec<PathBuf> {
        let mut tracks = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    tracks.extend(Self::scan_mp3s(&path));
                } else if path.extension().and_then(|e| e.to_str()) == Some("mp3") {
                    tracks.push(path);
                }
            }
        }
        tracks.sort();
        tracks
    }
}
