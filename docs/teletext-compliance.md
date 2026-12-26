# Teletext Specification Baseline

Telefact targets the World System Teletext (WST) family, starting with a
Level 1 baseline and progressing toward the enhanced levels defined in
ETS 300 706.

## References

- ETSI EN 300 706 V1.2.1 (2003-04), *Enhanced Teletext specification*:
  <https://www.etsi.org/deliver/etsi_en/300700_300799/300706/01.02.01_60/en_300706v010201p.pdf>
- *Broadcast Teletext Specification* (1976, BBC/IBA/BREMA):
  <https://www.blunham.com/Radar/Teletext/PDFs/TeletextSpec1976.pdf>

## Implemented baseline in `telefact-core`

| Area | Spec reference | Status |
| --- | --- | --- |
| Page geometry: 24 display rows of 40 columns | EN 300 706 clause 4 / 12 | 23 body rows plus Telefact header/status chrome; raw grid is 40 columns |
| Fixed eight-colour palette | EN 300 706 table 30 (CLUT 0) | Implemented in `color` (black, red, green, yellow, blue, magenta, cyan, white) |
| Spacing attributes `0x00-0x1F` | EN 300 706 clause 12.2, table 26 | Implemented in `grid::parse_wst_line` |
| Start-of-row defaults | EN 300 706 table 26 | Alpha White, steady, end box, normal size, contiguous mosaic graphics, black background, released mosaics, conceal off |
| Set-At / Set-After timing | EN 300 706 table 26 | Control cell uses previous state for Set-After codes, new state for Set-At codes |
| Double height `0x0D` | EN 300 706 table 26 code 0/D | Flag stored per cell; `telefact-render` stretches the glyph over the following row and ignores that row's cells in the covered columns |
| Conceal `0x18` | EN 300 706 table 26 code 1/8 | Flag stored per cell; cleared by colour codes; `telefact-render` renders spaces unless `reveal_conceal` is enabled |
| Flash `0x08` / steady `0x09` | EN 300 706 table 26 | Flag stored per cell; `telefact-render` blinks on frame clock (~1 Hz half-period) |
| Start box `0x0B` / end box `0x0A` | EN 300 706 table 26 | Flag stored per cell; box clipping model deferred |
| Contiguous / separated mosaics `0x19` / `0x1A` | EN 300 706 table 26 | Flag stored per cell; contiguous is the default; `telefact-render` draws 2x3 blocks with a background gap when separated |
| Hold / release mosaics `0x1E` / `0x1F` | EN 300 706 table 26 codes 1/E, 1/F | Held G1 block replaces attribute spaces; most recent mosaic code with bit 6 set; original separated form preserved; reset on mode or size change, not on release or colour change within mosaics mode |
| G1 block mosaics | EN 300 706 clause 15.7.1, table 47 | 6-bit pattern decoder (`mosaic_pattern`): bit 0-4 TL/TR/ML/MR/LL, bit 5 LR; codes `0x40-0x5F` take G0 alphanumerics |
| G0 character set and English national option subset | EN 300 706 clause 15.6.2, tables 35/36 | `charset` maps G0 codes to Unicode (`latin_g0_char`) and encodes/transliterates Unicode text into 7-bit G0 (`encode_text`); Primary and English subsets implemented |
| Feed text sanitisation | practical extension | `text` decodes HTML entities, strips tags, collapses whitespace and encodes to G0; RSS parser handles CDATA and sanitises all text fields |
| Page numbering 100-899 | EN 300 706 Annex A / E.15 | Validated in `page` and `admin` |
| CPU renderer | ETSI display conventions / Ceefax presentation | `telefact-render`: 40x25 active grid at 30x36 px cells (1200x900, exact 4:3) centred inside a one-cell black border on every side, giving a 42x27 cell / 1260x972 px default frame (`padding_cells = 1`, `0` restores edge-to-edge 1200x900); drawing is clipped to the active grid so the border stays black; embedded Modeseven font with pixel fallbacks for glyphs missing from the font; optional post-processing hook (no effects attached) |

## Presentation reference (mid-1990s Ceefax)

Screen formatting is a Telefact presentation choice, not part of the ETS 300 706
bitstream. Recovered mid-1990s Ceefax pages show story screens built from plain
text on black with coloured category/headline lines, rather than full-width red
boxed headers. Reference samples consulted:

- Ceefax page 131, 21 September 1994:
  <https://computer-legacy.com/res/teletext/0038/BBC1-19940921/131.html>
- Ceefax pages 101/102/131/134, 26 August 1995:
  <https://al.zerostem.io/~al/teletext/bbc1/1995-08-26-0006.1/131.html>

Telefact follows that clean approach:

- Row 0 header: page number, red service block, page indicator and UTC
  timestamp (`DD Mon HH:MM`). The timestamp appears only in this row. The
  service block always carries the `TELEFACT` service name (from
  `telefact_core::page::SERVICE_NAME`), never the RSS feed's channel title, so
  feed names such as "News Feed" cannot leak into or be truncated by the
  shared chrome.
- Rows 1-23 body: index template masthead/headlines as before; RSS story pages
  use wrapped yellow title text on black, one blank separator row, cyan
  description text, then an optional blank row and white link.
- Row 24 status: blank black by default. It optionally carries a single
  transient `StatusLine` message (`chrome::compose_screen_with_status` /
  `Renderer::render_page_with_status`) for feed/stream errors, alert
  notifications, rolling notices, or occasional ownership lines such as
  "Skyfeed and Telefact are products of Leak Technologies". It has no
  timestamp and no permanent green service/page blocks.
- `BoxPanel` remains available for genuinely boxed content but is not used for
  story or sample-page headers.

## Deliberately deferred

- ESC (1/B) switching between G0 sets per row and the other national option subsets beyond Primary/English.
- Level 1.5 non-spacing attributes and packets X/26.
- Level 2.5/3.5 spacing attributes `0x0E` (double width) and `0x0F` (double size); they currently occupy a cell with no state response.
- Box clipping model for newsflash/subtitle boxed regions (flags are stored per cell but no page-level box model yet).
- G3 smooth mosaics and line drawing, DRCS, objects.
- Row 0 header packet fields and decoder transmission packet parsing; pages are authored/constructed in-process for the broadcast pipeline.
- Post-processing effects (scanlines/CRT/static) are intentionally absent from the clean renderer; `telefact_render::PostProcess` is the reserved hook for a later slice.
- Fastext linking (future only).
