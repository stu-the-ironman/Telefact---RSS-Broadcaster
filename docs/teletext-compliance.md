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
| Double height `0x0D` | EN 300 706 table 26 code 0/D | Flag stored per cell; characters stretch into the following row (renderer resolution) |
| Conceal `0x18` | EN 300 706 table 26 code 1/8 | Flag stored per cell; cleared by colour codes; renderer shows spaces until revealed |
| Flash `0x08` / steady `0x09` | EN 300 706 table 26 | Flag stored per cell |
| Start box `0x0B` / end box `0x0A` | EN 300 706 table 26 | Flag stored per cell |
| Contiguous / separated mosaics `0x19` / `0x1A` | EN 300 706 table 26 | Flag stored per cell; contiguous is the default |
| Hold / release mosaics `0x1E` / `0x1F` | EN 300 706 table 26 codes 1/E, 1/F | Held G1 block replaces attribute spaces; most recent mosaic code with bit 6 set; original separated form preserved; reset on mode or size change, not on release or colour change within mosaics mode |
| G1 block mosaics | EN 300 706 clause 15.7.1, table 47 | 6-bit pattern decoder (`mosaic_pattern`): bit 0-4 TL/TR/ML/MR/LL, bit 5 LR; codes `0x40-0x5F` take G0 alphanumerics |
| Page numbering 100-899 | EN 300 706 Annex A / E.15 | Validated in `page` and `admin` |

## Deliberately deferred

- National option sub-sets and G0 character-set / ESC (1/B) handling.
- Level 1.5 non-spacing attributes and packets X/26.
- Level 2.5/3.5 spacing attributes `0x0E` (double width) and `0x0F` (double size); they currently occupy a cell with no state response.
- G3 smooth mosaics and line drawing, DRCS, objects.
- Row 0 header packet fields and decoder transmission packet parsing; pages are authored/constructed in-process for the broadcast pipeline.
- Post-processing effects (scanlines/CRT/static) are intentionally absent from the clean renderer; a hook is reserved for a later slice.
- Fastext linking (future only).
