# Done Log

## 2026-12-25 - Slice 3: broadcast runtime, service title and blank status row

### Completed
- Added `crates/telefact-broadcast` (library + headless `telefact-broadcast` binary) and workspace member:
  - `BroadcastRuntime` around `AdminService`, timestamped `FeedCache` and frame-exact `RotationSchedule`; admin edits persist, reload the rotation preserving the current page, and prune removed feed URLs.
  - Timestamp-driven feed refresh coordinator/worker with last-good retention, never-successful retry pacing, atomic cache persistence and a `FeedFetcher` seam.
  - Page library: index, RSS story pages per slot from cache, placeholders for missing feeds/unfilled slots, standby page.
  - Music playlist discovery/shuffle/concat files and `FfmpegSpec`/`FfmpegSupervisor` sidecar for file and/or RTMP output; credentials only from environment, redacted from logs/debug/errors, reconnect backoff with dropped frames while disconnected, 5 s shutdown timeout.
  - Runner/CLI: frame loop joins the live schedule at the current frame; multiple targets supported.
- Core/render: `SERVICE_NAME` constant; 10 s global RSS HTTP timeout (`fetch_feed_with_timeout`); optional `StatusLine` + `compose_screen_with_status` / `Renderer::render_page_with_status`.
- Presentation correction: `feed_to_pages_limited` always uses `Telefact` as the service name so the red top block never shows/truncates an RSS feed title; row 24 is blank black by default, with the old green `TELEFACT`/page blocks removed and transient status messages available only when supplied.
- FFmpeg hang fix: added `-shortest_buf_duration 0` before `-shortest` for playlist targets so looped audio + real-time rawvideo stdin cannot stall the frame writer.
- Removed temporary runner trace logging; updated `docs/teletext-compliance.md`, `changelog.md`, preview frames.

### Validation
- `cargo fmt -p telefact-core -p telefact-render -p telefact-broadcast -- --check` - clean.
- `cargo clippy -p telefact-core -p telefact-render -p telefact-broadcast --all-targets -- -D warnings` - clean.
- `cargo check --workspace` - passed.
- `cargo test -p telefact-core -p telefact-render -p telefact-broadcast` - 128 core + 26 render + 49 broadcast lib + 8 broadcast bin = 211 passed, 0 failed.
- Release local smoke: 3 consecutive 50-frame records with the looped KPM track, all exit 0 in ~2.0-2.4 s; `ffprobe` shows H.264 1260x972 `yuv420p` 25 fps, 50 frames / 2.000 s video, AAC 48 kHz stereo 1.984 s.
- Extracted encoded frames and regenerated previews inspected: red service block says `Telefact` (not `News Fee`), yellow story title on black, row 24 blank; `status.ppm` preview shows the optional transient status line.
- Encoding/glyph scan of changed text files and `git diff --check` - clean.

### Intentionally excluded
- Pre-existing uncommitted changes in `src/app.rs`, `src/main.rs`, `src/templates.rs` remain untouched and uncommitted.
- No `telefact-tui` crate yet; no live RTMP ingest or live network RSS fetch was exercised in this environment (timeout path covered by a local stalled TCP server test).

### Follow-ups
- Slice 4: `telefact-tui` OpenTUI interactive control room wired to `BroadcastRuntime`/`AdminService`, shared palette/chrome.
- Remaining spec work: ESC/national option switching per row, double width/size (`0x0E`/`0x0F`), box clipping model, Level 1.5 X/26, G3 line drawing.
- Replace the prototype KPM music before full broadcast (user confirmed prototype/testing only).

---

## 2026-12-25 - Slice 2 follow-up: clean Ceefax-style headers and status row

### Completed
- Replaced RSS story title `BoxPanel` headers with clean yellow Teletext text on black: the full title wraps at 38 cells onto as many rows as needed (no truncation), followed by one blank row, then the cyan description and the optional blank row plus white link.
- Removed the red `BoxPanel` from `TeletextPage::default_sample`; the "Telefact RSS Reader" block is now plain yellow/white/cyan content. `BoxPanel` and its renderer remain available for genuinely boxed pages, covered by a direct test.
- Made row 24 status-only: green `TELEFACT` and page indicator blocks stay on the left, while columns 14-39 remain blank black for status text. The timestamp remains only in row 0.
- Updated `examples/preview.rs` so the story preview shows a wrapped two-line yellow headline and the new layout; regenerated and inspected all four 1260x972 preview PNGs.
- Added mid-90s Ceefax presentation notes to `docs/teletext-compliance.md` and updated `changelog.md`.

### Validation
- `cargo fmt -p telefact-core -p telefact-render -- --check` - clean.
- `cargo clippy -p telefact-core -p telefact-render --all-targets -- -D warnings` - clean.
- `cargo check --workspace` - passed.
- `cargo test -p telefact-core -p telefact-render` - 126 core + 25 render tests passed, 0 failed. New/updated tests cover wrapped title rows, blank separator, cyan description, black backgrounds/no header borders, explicit `BoxPanel` rendering, and the timestamp-free status row.
- Regenerated preview frames at 1260x972 and inspected the PNGs visually: story and sample pages have no red header boxes, the title shows yellow on black with a blank separator, the header keeps the yellow timestamp, and row 24 shows only the green service/page blocks on black.

### Intentionally excluded
- Pre-existing uncommitted changes in `src/app.rs`, `src/main.rs`, `src/templates.rs` remain untouched and uncommitted.

### Follow-ups
- Slice 3: `telefact-broadcast` runtime (AdminService, refresh loop, cache persistence, rotation timeline, FFmpeg sidecar).
- Slice 4: `telefact-tui` OpenTUI viewer/admin control room.

---

## 2026-12-25 - Slice 2 follow-up: Ceefax black border

### Completed
- Added `RenderConfig::padding_cells` (default `1`; `0` restores edge-to-edge output) and exported `DEFAULT_PADDING_CELLS`.
- Default frame geometry is now 1260x972 (42x27 cells at 30x36 px): the active 40x25 grid (1200x900, exact 4:3) centred inside a one-cell black border on every side. Chosen as the thin frame Teletext pages show around their content on Ceefax.
- Added `from_cell_size_with_padding` / `from_frame_size_with_padding` and `content_width` / `content_height` / `content_origin`; padded-geometry validation rejects sizes that are not whole multiples of 42x27 cells.
- Clipped cell backgrounds, glyphs and mosaics to the active grid so double-height content on the last row cannot paint into the border.
- Updated `BroadcastSettings` default output geometry to 1260x972 at 25 fps.
- Updated `docs/teletext-compliance.md` renderer baseline and regenerated the preview pages at 1260x972.

### Validation
- `cargo fmt -p telefact-core -p telefact-render -- --check` - clean.
- `cargo clippy -p telefact-core -p telefact-render --all-targets -- -D warnings` - clean.
- `cargo test -p telefact-core -p telefact-render` - 124 core + 25 render tests passed, 0 failed.
- `cargo run -p telefact-render --example preview -- <dir>` produced index/story/sample/glyphs at 1260x972; converted PNGs inspected visually: black border is one cell on every side and active content is unchanged.
- Encoding/glyph scan of changed files - clean.

### Intentionally excluded
- Pre-existing uncommitted changes in `src/app.rs`, `src/main.rs`, `src/templates.rs` remain untouched and uncommitted.

### Follow-ups
- Slice 3: `telefact-broadcast` runtime (AdminService, refresh loop, cache persistence, rotation timeline, FFmpeg sidecar).
- Slice 4: `telefact-tui` OpenTUI viewer/admin control room.
- Existing configs that explicitly pinned `broadcast.width = 1200` / `height = 900` will need updating to 1260x972 for the bordered default; the renderer can opt out with `padding_cells = 0` once the broadcast runtime wires `BroadcastSettings` into `RenderConfig`.

---

## 2026-12-22 - Slice 2: text pipeline, timing/cache, `telefact-render`

### Completed
- Added `charset` module with `NationalOption` (Primary, English), G0 Unicode mapping (`latin_g0_char`), `encode_glyph` and Unicode-to-G0 `encode_text` with punctuation normalisation and accent transliteration.
- Added `text` module: HTML entity decoder, tag stripper, whitespace collapse, `clean_feed_text` and `sanitize_feed_text`.
- Updated RSS parsing to handle `CDATA`, avoid dropping text with unknown named entities, and sanitise feed titles, item titles/descriptions/links into G0 text. Story pages reserve rows 0-2 for the title panel.
- Rewrote `wrap_text` to measure cells per character, pad to width and split overlong words.
- Added `cache` module (`rss` feature): timestamped `FeedCache` (success/failure tracking, last-good retention, explicit-`now` refresh due/staleness, `due_sections_for_refresh`, URL pruning, JSON round-trip and atomic save).
- Added `timing` module: exact rational frame duration/index conversion, `FrameClock`, carousel slot timeline alignment with `slot_at_frame`/`slot_at_time` and UTC Teletext timestamp formatting.
- Added `RotationEngine::set_slot` / `current_index`.
- Added overwrite test for `ConfigSettings::save_to`; fixed the leftover-temp test filter to scope to its own file.
- Changed default broadcast geometry to 1200x900 (30x36 px cells, 25 fps, exact 4:3).
- Created `crates/telefact-render`:
  - `Frame` RGBA buffer with clipped rect/pixel operations.
  - `Renderer` using embedded `Assets/Fonts/Modeseven.ttf` (fontdue rasteriser), hard-thresholded coverage for crisp Teletext pixels.
  - `RenderConfig` defaults to 1200x900 @ 25 fps; validates frame/cell/fps inputs; derives from `BroadcastSettings`.
  - Renders alpha glyphs with UK national subset mapping, fallback 8x8 pixel glyphs for missing arrows/en dash/double vertical bar/filled square (fitted to cell aspect without overflow), 6-block mosaics (contiguous/separated), double-height vertical stretch overriding the following row, flash phase, conceal/reveal, and optional `PostProcess` stages.
  - Added `examples/preview.rs` preview exporter (1200x900 PPM per page; convert to PNG with FFmpeg).

### Validation
- `cargo check --workspace` - passed (root `telefact`, `telefact-core`, `telefact-render`).
- `cargo clippy -p telefact-core -p telefact-render --all-targets -- -D warnings` - passed.
- `cargo test -p telefact-core -p telefact-render` - 124 core tests + 22 render tests passed, 0 failed.

### Intentionally excluded
- Pre-existing uncommitted changes in `src/app.rs`, `src/main.rs`, `src/templates.rs` are still untouched and uncommitted.
- No broadcast or TUI crate yet; the renderer is CPU-only and not wired to FFmpeg/OpenTUI.

### Follow-ups
- Slice 3: `telefact-broadcast` runtime owning `AdminService`, feed refresh loop driven by `due_sections_for_refresh`, cache persistence, rotation timeline, and FFmpeg sidecar (raw RGBA @ 25 fps + music playlist to file or RTMP).
- Slice 4: `telefact-tui` OpenTUI viewer/admin control room using shared palette/chrome and font-surface rule.
- Remaining spec work: ESC/national option switching per row, double width/size (0x0E/0x0F), box clipping model, Level 1.5 X/26, G3 line drawing.

---

## 2026-12-22 - Slice 1: Cargo workspace and `telefact-core`

### Completed
- Converted the root `Cargo.toml` into a Cargo workspace (`members = [".", "crates/telefact-core"]`, resolver 2) while keeping the existing `telefact` egui package buildable.
- Created `crates/telefact-core` (version `0.3.0`) as the UI-independent Teletext core:
  - `color`: fixed eight-colour ETS 300 706 Level 1 palette with RGB, hex and ANSI mappings.
  - `grid`: 40-column cells/rows with teletext attributes, mosaic pattern decoding, escaped TTI parser, and a raw WST Level 1 spacing-attribute decoder aligned with ETSI EN 300 706 V1.2.1 clause 12.2 / table 26 and table 47.
  - `page`: `TeletextPage`, content lines, box panels, text wrapping and page-number validation (`100-899`).
  - `chrome`: shared 25-row screen composition (header, 23 body rows, status row) for all renderers.
  - `templates`: page-100 headline index builder with sub-page pagination.
  - `rss`: RSS parser, `feed_to_pages` / `feed_to_pages_limited` (feature `rss`, enabled by default).
  - `config`: section/rotation/broadcast/effect settings, migration from legacy `rss_feeds` and `rss_page_start`, atomic save.
  - `admin`: `AdminService` with validated add/update/remove/enable/move/reorder of sections, rotation settings and save.
  - `rotation`: linear carousel slot builder and `RotationEngine` with live reload preserving the current page when it still exists.
- Recorded the specification baseline and conformance notes in `docs/teletext-compliance.md`.
- Updated `changelog.md` and created this `DONE.md`.

### Spec corrections made during review
- Start-of-row defaults are Alpha White, steady, end box, normal size, contiguous mosaic graphics, black background, released mosaics (previous draft defaulted to separated graphics).
- Spacing attributes now honour Set-At vs Set-After cell timing.
- Mosaic colour mapping fixed to `0x10 = black` through `0x17 = white`.
- G1 columns 4/5 (`0x40-0x5F`) decode from G0 in mosaic mode.
- Hold Mosaics substitutes held G1 blocks on attribute cells, tracks the most recent mosaic character with bit 6 set, preserves original separated/contiguous form, and resets only on alpha/mosaic mode change or actual size change.

### Validation
- `cargo check --workspace` - passed (root `telefact` + `telefact-core`).
- `cargo clippy -p telefact-core --all-targets -- -D warnings` - passed.
- `cargo test -p telefact-core` - 85 passed, 0 failed.
- `cargo fmt -p telefact-core -- --check` - clean after formatting.

### Intentionally excluded from this slice
- Pre-existing uncommitted changes in `src/app.rs`, `src/main.rs` and `src/templates.rs` are left untouched and uncommitted.
- Renderer, broadcast and OpenTUI crates (`telefact-render`, `telefact-broadcast`, `telefact-tui`) remain for subsequent slices.

### Follow-ups
- Slice 2: `telefact-render` (CPU grid to RGBA frames using the shared palette and `Assets/Fonts/Modeseven.ttf`, double-height resolution, mosaic blocks, optional post-processing hook).
- Slice 3: `telefact-broadcast` (carousel driven by `RotationEngine`, Creative Commons music playlist, FFmpeg sidecar for local file or RTMP output).
- Slice 4: `telefact-tui` (OpenTUI viewer and admin control room using the shared palette; admin UI wired to `AdminService`).
- Later spec progression: national option subsets/ESC handling, G0/G1 Unicode mapping, Level 1.5 X/26 enhancements and G3 line drawing.
