# Done Log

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
