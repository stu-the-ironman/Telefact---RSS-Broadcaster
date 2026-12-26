# Changelog

---

## [0.3.0] - 2026-12-25 (slice 3: broadcast runtime, service title and blank status row)
### Added
- `crates/telefact-broadcast` workspace member with library and headless `telefact-broadcast` binary:
  - `BroadcastRuntime`: thread-safe runtime owning `AdminService`, timestamped `FeedCache` and `RotationSchedule`; live admin mutations persist atomically, rebuild the rotation while preserving the current page when it still exists, and prune removed feed URLs from the cache.
  - Refresh worker and `RefreshCoordinator`: refresh due sections using explicit timestamps, keep last-good feeds on failure, pace retries for never-successful feeds, persist the cache atomically, and prune removed URLs; network sits behind the `FeedFetcher` trait (`HttpFeedFetcher`).
  - `PageLibrary` / `build_page_library`: index page plus RSS story pages per rotation slot from cached feeds, placeholders for missing feeds/unfilled slots, and a standby page. Every real story page uses the shared `SERVICE_NAME`.
  - `RotationSchedule`: exact frame-proportional rotation built from core `build_rotation` / `build_slot_timeline`; `reload` preserves the current page and elapsed dwell, or resets when the page is removed.
  - `MusicPlaylist`: recursive audio discovery, optional deterministic shuffle, and concat playlist files.
  - `FfmpegSpec` / `FfmpegSupervisor`: raw RGBA 1260x972 @ 25 fps sidecar, H.264 `yuv420p` with 2 s GOP, optional looped/shuffled music as AAC 48 kHz stereo; file and/or RTMP targets with one sidecar per target sharing the playlist. RTMP credentials come only from configured environment variables and are redacted from debug/log output and errors; reconnects use exponential backoff, frames are dropped while disconnected and output resumes on the live schedule; shutdown closes stdin, waits up to 5 s, then kills the encoder.
  - `BroadcastRunner` and CLI (`--config`, `--cache`, `--record`, `--rtmp`, `--music-dir`, `--ffmpeg`, `--frames`): targets from flags or config/environment; the frame loop joins the live schedule at the current frame and runs the feed worker alongside rendering.
- `telefact-core`: `SERVICE_NAME` (`TELEFACT`) constant exported from `page`/crate root; `fetch_feed_with_timeout` and `FEED_FETCH_TIMEOUT` (10 s global HTTP timeout) so stalled hosts cannot block the refresh worker or shutdown.
- `telefact-core::chrome`: optional `StatusLine` (`notice`/`alert`/`error`) and `compose_screen_with_status`; `Renderer::render_page_with_status` in `telefact-render`.

### Changed
- RSS story pages (including the empty-feed page) now always carry the `Telefact` service name from `feed_to_pages_limited` instead of the RSS channel title; the red header block no longer shows/truncates names such as "News Fee".
- Row 24 is blank on black by default; the permanent green `TELEFACT`/page-indicator blocks are removed. Timestamp remains only on row 0. Row 24 appears only when a transient `StatusLine` is supplied (errors, notices/alerts, rolling notices or occasional ownership lines).
- `examples/preview.rs` story pages show the Telefact service title and exports an extra `status.ppm` demonstrating a transient row-24 status message.
- FFmpeg playlist targets add `-shortest_buf_duration 0` before `-shortest`: FFmpeg's default shortest-stream buffering could stop draining the rawvideo pipe and block the frame writer when audio was looped; the looping audio input keeps `-re` pacing so it cannot decode ahead of the video pipe.

### Validation
- `cargo fmt -p telefact-core -p telefact-render -p telefact-broadcast -- --check` - clean.
- `cargo clippy -p telefact-core -p telefact-render -p telefact-broadcast --all-targets -- -D warnings` - clean.
- `cargo check --workspace` - passed.
- `cargo test -p telefact-core -p telefact-render -p telefact-broadcast` - 128 core + 26 render + 49 broadcast library + 8 broadcast binary tests passed, 0 failed.
- Release local smoke: 3 consecutive `telefact-broadcast --frames 50 --record ...` runs exited 0 with looped KPM music; each MP4 verified with `ffprobe` as H.264 1260x972 `yuv420p` 25 fps, 50 frames, 2.000 s video plus AAC 48 kHz stereo 1.984 s audio.
- Extracted smoke frames and regenerated previews checked visually: red header block reads `Telefact` (not the feed title), story titles are yellow on black, and row 24 is blank.
- Not verified in this slice: a real RTMP ingest endpoint, a live network RSS fetch (the timeout is covered by a local stalled-TCP-server test), and separate human visual review.

---

## [0.3.0] - 2026-12-25 (slice 2 follow-up: clean Ceefax-style headers and status row)
### Changed
- RSS story headers are now clean, wrapped yellow Teletext text on black instead of full-width red `BoxPanel` borders; one blank row separates the headline from the cyan description (optional blank row plus white link unchanged). Long titles wrap at 38 cells instead of being truncated.
- `TeletextPage::default_sample` no longer embeds a red `BoxPanel`: the "Telefact RSS Reader" section is plain yellow/white/cyan text. `BoxPanel` remains available and tested for explicitly boxed content.
- Row 24 is status-only: green `TELEFACT` and page blocks on the left, trailing columns left clear for status text. The timestamp now appears only in the row 0 header.
- `examples/preview.rs` story page now uses the same clean header layout and exercises a two-line wrapped headline; all preview frames regenerated at 1260x972.
- Recorded the mid-90s Ceefax presentation reference in `docs/teletext-compliance.md`.

### Validation
- `cargo fmt -p telefact-core -p telefact-render -- --check` clean.
- `cargo clippy -p telefact-core -p telefact-render --all-targets -- -D warnings` clean.
- `cargo check --workspace` passed.
- `cargo test -p telefact-core -p telefact-render` - 126 core + 25 render tests passed, 0 failed; preview frames regenerated at 1260x972 and visually checked (no red header borders, timestamp only in the top row, status row carries only the green service/page blocks).

---

## [0.3.0] - 2026-12-25 (slice 2 follow-up: Ceefax black border)
### Added
- `RenderConfig::padding_cells` (default `1`) plus `DEFAULT_PADDING_CELLS`, `from_cell_size_with_padding` and `from_frame_size_with_padding` for configurable whole-cell borders around the 40x25 Teletext grid.
- `RenderConfig::content_width`, `content_height`, `content_origin` and frame-size constructors now account for padding.

### Changed
- Default rendered frame is now 42x27 cells = 1260x972 px at 25 fps: the active 40x25 grid at 30x36 px cells (1200x900, exact 4:3) sits inside a one-cell black border on every side, following Ceefax's thin blank frame. Set `padding_cells = 0` for the previous edge-to-edge 1200x900 output.
- Glyph, mosaic and cell-background drawing is clipped to the active grid so double-height cells on the last row cannot spill into the border; post-processors still receive the whole padded frame.
- `BroadcastSettings` default output geometry is now 1260x972 at 25 fps to match rendered frames.
- `examples/preview.rs` PPM output is now 1260x972 per page by default.

### Validation
- `cargo fmt -p telefact-core -p telefact-render -- --check` clean.
- `cargo clippy -p telefact-core -p telefact-render --all-targets -- -D warnings` clean.
- `cargo test -p telefact-core -p telefact-render` - 124 core + 25 render tests passed, 0 failed; preview frames regenerated at 1260x972 and visually checked (one-cell black border on all sides, active content unchanged).

---

## [0.3.0] - 2026-12-22 (slice 2: text pipeline, timing/cache, CPU renderer)
### Added
- `charset` module: `NationalOption` (Primary and English UK subsets), G0 Unicode mapping via `latin_g0_char`, reverse lookup and `encode_text` transliteration for arbitrary Unicode/RSS text.
- `text` module: HTML entity decoding, tag stripping, whitespace collapsing and `sanitize_feed_text` (one G0 cell per character).
- `cache` module (`rss` feature): timestamped `FeedCache` entries (`fetched_at`, `attempted_at`, `last_error`), last-good retention on failed refreshes, explicit-`now` refresh-due checks, `due_sections_for_refresh`, and atomic JSON persistence.
- `timing` module: drift-free rational frame math (`nanos_to_frames`, `frames_to_nanos`), `FrameClock`, frame-accurate carousel `build_slot_timeline` / `slot_at_frame` / `slot_at_time`, and `format_timestamp_utc`.
- `RotationEngine::set_slot` / `current_index` for explicit slot jumps.
- New `crates/telefact-render` crate: pure-CPU 40x25 grid to RGBA frame renderer.
  - Embedded `Modeseven.ttf`, default 1200x900 (exact 4:3, 30x36 px cells) at 25 fps, configurable cell/frame size and fps.
  - Double-height glyphs stretched over the following row (which is ignored in those columns), 2x3 contiguous/separated mosaics, flash phase, conceal reveal option.
  - Built-in pixel fallbacks for UK glyphs missing from Modeseven (arrows, en dash, double vertical bar, filled square), scaled to fit the cell aspect without overflowing even in tiny cells.
  - Optional `PostProcess` pipeline hook for future effects; no effects attached by default.
  - `examples/preview.rs`: renders index, story, sample and glyph pages to PPM files for inspection/conversion with FFmpeg.

### Changed
- RSS parser now handles CDATA sections, preserves unknown HTML entities for sanitisation, and stores sanitised G0 text for titles, descriptions, links and feed titles.
- `wrap_text` measures characters/cells rather than UTF-8 bytes and splits words longer than the line width.
- RSS story pages leave rows 0-2 for the title panel so description text is no longer overwritten.
- `BroadcastSettings` default geometry is now 1200x900 at 25 fps.
- `ConfigSettings::save_to` now has an explicit overwrite test.
- Workspace members now include `crates/telefact-render`.

---

## [0.3.0] - 2026-12-22 (slice 1: core workspace)
### Added
- Cargo workspace root retaining the legacy `telefact` egui package, with a new UI-independent `crates/telefact-core` crate.
- ETS 300 706 Level 1 grid/cell model (`40x24` page area plus Telefact chrome) with spacing attributes per clause 12.2: Set-At/Set-After timing, hold/release mosaics, contiguous/separated graphics, double height, flash, conceal and boxing flags.
- Raw WST row decoder aligned with Table 26 and Table 47 defaults: contiguous graphics at start of row, G0 alphanumerics at G1 columns 4/5, and held-mosaic rules (bit 6 selection, original separated form, reset on mode/size change only).
- Fixed eight-colour Teletext palette with RGB, hex and ANSI mappings shared by every frontend.
- Section-based config schema with migration from legacy `rss_feeds`/`rss_page_start`, atomic save, and an admin service for adding, updating, removing, enabling and reordering sections plus rotation settings.
- Rotation engine, RSS parsing and `feed_to_pages`, index page templates, and shared header/status chrome.
- `docs/teletext-compliance.md` recording the specification baseline and Level 1 conformance notes.

### Changed
- `Cargo.toml` is now a workspace root; the existing egui package builds unchanged.

---

## [0.1.10]
- New changes

---

## [0.1.7.1] - 2025-04-03
### Added
- `EnableMusic` toggle support from `config.json` to allow testing without audio playback.
- Debug message confirms when music is disabled via config.

### Changed
- Updated `ConfigManager` to log warnings if `config.json` is missing, and fallback to defaults.

---

## [0.1.10] - 2025-04-14
### Added
- Background music system now plays MP3s from nested subdirectories inside `Assets/Music`.
- Expanded debug logs with clearer labels (e.g., "[MusicManager]") for easier diagnostics.

### Changed
- Timestamp in header now correctly appears fully in yellow.
- Improved variable naming in `MainForm` for better code readability.

### Fixed
- Added a line of padding between the header and the content text for better readability.

### Changed
- Updated the header format to dynamically space sections (`pageNumber`, `serviceName`, `pageIndicator`, and `timestamp`) to resemble the Teletext format.

---

## [0.1.9] - 2025-04-14
### Added
- Configurable `cellWidth` and `cellHeight` for Teletext standards.
- New visual effects: static, scanlines, banding flicker, and rolling scanline.
- Support for dynamic font loading from `Assets/Fonts`.

### Changed
- Refactored `Renderer` to use configurable grid dimensions.
- Improved `Effects` class to modularize visual effects logic.

### Fixed
- Resolved duplicate `Compile` item issue in the `.csproj` file.
- Fixed missing methods in `Effects` and properties in `ConfigSettings`.

---

## [0.1.8] - 2025-04-13
### Added
- Modular `Renderer` with support for header/footer rendering.
- Grid-aligned layout for consistent Teletext rendering.

### Changed
- Improved layout logic for better alignment with Teletext standards.

### Fixed
- Resolved layout inconsistencies in the header/footer.

---

## [0.1.7] - 2025-04-03
### Added
- Background music system now plays MP3s from nested subdirectories inside `Assets/Music`.
- Expanded debug logs with clearer labels (e.g., "[MusicManager]") for easier diagnostics.

### Changed
- Timestamp in header now correctly appears fully in yellow.
- Improved variable naming in `MainForm` for better code readability.

### Fixed
- Subheader is now consistently displayed.
- Fixed previously incorrect timestamp coloring where the first character wasn't styled.

---

## [v0.1.6] - 2025-03-31

### Added
- Dynamic page handling with RSS feed integration.
- Static page handling for non-changing content (index, emergency contacts, etc.).
- Customizable RSS feed update interval.
- Caching for RSS feed data to avoid redundant fetches.
- Support for both dynamic and static pages in the Teletext UI.

### Changed
- Improved page rendering logic to accommodate both dynamic and static content.
- Refined overall UI structure for better user experience.

### Fixed
- Optimized performance when checking for RSS feed updates.
- Improved handling of invalid RSS feed data.

---

## [v0.1.5] - 2025-03-18

### Added
- Subpage cycling functionality with timer-based subpage navigation.
- Mock content and placeholder data for testing purposes.

### Changed
- Refined header layout and dynamic clock functionality.
- Added page number cycling for dynamic pages.

---

## [v0.1.4] - 2025-03-12

### Added
- Dynamic clock in the header with real-time updates.

### Changed
- Adjusted layout to improve readability of page numbers and service name.

---

## [v0.1.3] - 2025-03-05

### Added
- Basic Teletext window with background and color palette.
