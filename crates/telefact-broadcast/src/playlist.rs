//! Background music discovery and FFmpeg concat playlist files.
//!
//! The prototype CC/KPM library under `Assets/Music` is a temporary test
//! source; nothing here special-cases it. Tracks are discovered recursively
//! in deterministic sorted order, optionally shuffled with a reproducible
//! seed, and written to an FFmpeg `concat` demuxer list with safe quoting.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

/// Audio extensions picked up from the music directory.
pub const AUDIO_EXTENSIONS: &[&str] = &["mp3", "ogg", "oga", "flac", "m4a", "aac", "wav"];

static PLAYLIST_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum PlaylistError {
    #[error("failed to read music directory '{path}': {source}")]
    ReadDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("failed to write playlist file '{path}': {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Ordered list of local audio tracks for the FFmpeg sidecar.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MusicPlaylist {
    tracks: Vec<PathBuf>,
}

impl MusicPlaylist {
    /// Scan `dir` recursively for supported audio files.
    ///
    /// A missing directory yields an empty playlist (video-only output);
    /// other directory read failures are reported. Shuffle is deterministic
    /// for a given `seed`.
    pub fn discover(dir: &Path, shuffle: bool, seed: u64) -> Result<Self, PlaylistError> {
        let mut tracks = Vec::new();
        match fs::metadata(dir) {
            Ok(meta) if meta.is_dir() => scan_dir(dir, &mut tracks)?,
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(PlaylistError::ReadDir {
                    path: dir.to_path_buf(),
                    source,
                });
            }
        }
        tracks.sort();
        if shuffle {
            shuffle_tracks(&mut tracks, seed);
        }
        Ok(Self { tracks })
    }

    pub fn from_tracks(tracks: Vec<PathBuf>) -> Self {
        Self { tracks }
    }

    pub fn tracks(&self) -> &[PathBuf] {
        &self.tracks
    }

    pub fn into_tracks(self) -> Vec<PathBuf> {
        self.tracks
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Write an FFmpeg `concat` demuxer playlist to `path`.
    pub fn write_concat_file(&self, path: &Path) -> Result<(), PlaylistError> {
        if let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|source| PlaylistError::Write {
                path: path.to_path_buf(),
                source,
            })?;
        }
        let mut contents = String::new();
        for track in &self.tracks {
            contents.push_str("file '");
            contents.push_str(&escape_concat_path(track));
            contents.push_str("'\n");
        }
        let write_result = (|| -> io::Result<()> {
            let mut file = fs::File::create(path)?;
            file.write_all(contents.as_bytes())?;
            file.flush()
        })();
        if let Err(source) = write_result {
            let _ = fs::remove_file(path);
            return Err(PlaylistError::Write {
                path: path.to_path_buf(),
                source,
            });
        }
        Ok(())
    }

    /// Write the playlist to a uniquely named temporary file that is removed
    /// when the returned guard is dropped.
    pub fn write_temp_file(&self) -> Result<PlaylistFile, PlaylistError> {
        let id = PLAYLIST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "telefact-playlist-{}-{id}-{nanos}.txt",
            std::process::id()
        ));
        self.write_concat_file(&path)?;
        Ok(PlaylistFile { path })
    }
}

/// Temp playlist file guard; deletes the file on drop.
#[derive(Debug)]
pub struct PlaylistFile {
    path: PathBuf,
}

impl PlaylistFile {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PlaylistFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn scan_dir(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), PlaylistError> {
    let read_dir = fs::read_dir(dir).map_err(|source| PlaylistError::ReadDir {
        path: dir.to_path_buf(),
        source,
    })?;
    for entry in read_dir {
        let entry = entry.map_err(|source| PlaylistError::ReadDir {
            path: dir.to_path_buf(),
            source,
        })?;
        let file_type = entry.file_type().map_err(|source| PlaylistError::ReadDir {
            path: dir.to_path_buf(),
            source,
        })?;
        if file_type.is_dir() {
            scan_dir(&entry.path(), out)?;
        } else if file_type.is_file() {
            let is_audio = entry
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| AUDIO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
                .unwrap_or(false);
            if is_audio {
                out.push(entry.path());
            }
        }
    }
    Ok(())
}

fn shuffle_tracks(tracks: &mut [PathBuf], seed: u64) {
    let mut state = if seed == 0 {
        0x9E37_79B9_7F4A_7C15
    } else {
        seed
    };
    for i in (1..tracks.len()).rev() {
        let j = (next_xorshift(&mut state) % (i as u64 + 1)) as usize;
        tracks.swap(i, j);
    }
}

fn next_xorshift(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

/// Absolute path with forward slashes and FFmpeg single-quote escaping.
fn escape_concat_path(path: &Path) -> String {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let normalized = absolute.to_string_lossy().replace('\\', "/");
    normalized.replace('\'', "'\\''")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "telefact-playlist-{name}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, b"not really audio").unwrap();
    }

    #[test]
    fn discovers_audio_recursively_in_sorted_order() {
        let dir = temp_dir("discover");
        touch(&dir.join("b.mp3"));
        touch(&dir.join("a.WAV"));
        touch(&dir.join("notes.txt"));
        touch(&dir.join("nested").join("c.ogg"));
        touch(&dir.join("nested").join("cover.jpg"));

        let playlist = MusicPlaylist::discover(&dir, false, 1).unwrap();
        assert_eq!(
            playlist.tracks(),
            &[
                dir.join("a.WAV"),
                dir.join("b.mp3"),
                dir.join("nested").join("c.ogg"),
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_or_non_directory_music_dir_yields_empty_playlist() {
        let dir = temp_dir("empty");
        let missing = dir.join("does-not-exist");
        assert!(MusicPlaylist::discover(&missing, true, 7)
            .unwrap()
            .is_empty());

        let file = dir.join("single.mp3");
        touch(&file);
        assert!(MusicPlaylist::discover(&file, true, 7).unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shuffle_is_reproducible_for_a_seed_and_changes_order() {
        let tracks: Vec<PathBuf> = (0..12)
            .map(|i| PathBuf::from(format!("track-{i:02}.mp3")))
            .collect();

        let seed = 0x5EED_u64;
        let mut first = tracks.clone();
        let mut second = tracks.clone();
        shuffle_tracks(&mut first, seed);
        shuffle_tracks(&mut second, seed);
        assert_eq!(first, second);
        assert_ne!(first, tracks);
        assert_eq!(first.len(), 12);

        let playlist = MusicPlaylist::from_tracks(first.clone());
        assert_eq!(playlist.tracks(), first.as_slice());

        // Different seeds give different orders for this fixture.
        let mut other = tracks;
        shuffle_tracks(&mut other, seed + 1);
        assert_ne!(other, first);
    }

    #[test]
    fn concat_file_quotes_and_normalises_paths() {
        let dir = temp_dir("concat");
        let a = dir.join("Don't Stop.mp3");
        let b = dir.join("nested").join("Track Two.ogg");
        let playlist = MusicPlaylist::from_tracks(vec![a.clone(), b.clone()]);
        let list_path = dir.join("playlist.txt");
        playlist.write_concat_file(&list_path).unwrap();
        let text = fs::read_to_string(&list_path).unwrap();

        let expected_a = a
            .to_string_lossy()
            .replace('\\', "/")
            .replace('\'', "'\\''");
        let expected_b = b
            .to_string_lossy()
            .replace('\\', "/")
            .replace('\'', "'\\''");
        assert_eq!(text, format!("file '{expected_a}'\nfile '{expected_b}'\n"));
        assert!(text.contains("'\\''"));
        assert!(text
            .lines()
            .all(|line| line.starts_with("file '") && line.ends_with('\'')));
        assert_eq!(text.lines().count(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn temp_playlist_guard_removes_file_on_drop() {
        let playlist = MusicPlaylist::from_tracks(vec![PathBuf::from("a.mp3")]);
        let path = {
            let guard = playlist.write_temp_file().unwrap();
            let path = guard.path().to_path_buf();
            assert!(path.exists());
            path
        };
        assert!(!path.exists());
    }
}
