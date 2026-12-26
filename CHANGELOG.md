# Changelog

## 0.2.0

- `TranslateTransform` returns an error; it used to mark unchanged text as translated.
- CSV: quoted fields work, column order is kept, output is quoted, fields are
  no longer trimmed, and rows of the wrong width are errors.
- Subtitles: CRLF files split into cues; MM:SS.mmm and cue settings are read;
  bad timestamps are errors instead of 0; empty cues are kept.
- Audio chunks cover the stated duration (16-bit mono by default).
- Assemblers return an error instead of dropping or overwriting data.
- `SummarizeTransform` adds no trailing newline and keeps shared metadata.
- Ratios with nothing to measure are NaN, not 1.0. NaN CR is flagged.
- `ForgePipeline::conservation_ratio` (always 1.0) is removed.
- CRLF paragraphs split; code blocks keep indentation; search order is stable.
