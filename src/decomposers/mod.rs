use std::collections::HashMap;

use crate::{Decomposer, Result, Tile, TileKind, Uuid};

pub(crate) fn utf8(input: &[u8]) -> Result<&str> {
    let text = std::str::from_utf8(input).map_err(|e| failed(format!("invalid UTF-8: {e}")))?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(text))
}

fn failed(message: impl Into<String>) -> crate::ForgeError {
    crate::ForgeError::DecompositionFailed(message.into())
}

/// Runs of non-blank lines, joined with `\n` (so CRLF input works too).
fn blocks(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    lines
        .split(|l| l.trim().is_empty())
        .filter(|b| !b.is_empty())
        .map(|b| b.join("\n"))
        .collect()
}

/// RFC 4180 records. Blank lines are skipped; fields are kept as written.
pub(crate) fn parse_csv(text: &str, delimiter: char) -> Result<Vec<(Vec<String>, String)>> {
    if !delimiter.is_ascii() || matches!(delimiter, '"' | '\r' | '\n') {
        return Err(failed("unsupported CSV delimiter"));
    }
    let mut records = Vec::new();
    let (mut fields, mut field) = (Vec::new(), String::new());
    let (mut in_quotes, mut quoted, mut start) = (false, false, 0);
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if in_quotes {
            if c != '"' {
                field.push(c);
            } else if chars.next_if(|&(_, n)| n == '"').is_some() {
                field.push('"');
            } else {
                in_quotes = false;
                if chars
                    .peek()
                    .is_some_and(|&(_, n)| n != delimiter && n != '\r' && n != '\n')
                {
                    return Err(failed("text after a closing quote"));
                }
            }
        } else if c == '"' && field.is_empty() && !quoted {
            in_quotes = true;
            quoted = true;
        } else if c == delimiter {
            fields.push(std::mem::take(&mut field));
            quoted = false;
        } else if c == '\n' || (c == '\r' && chars.peek().is_some_and(|&(_, n)| n == '\n')) {
            if c == '\r' {
                chars.next();
            }
            if !(fields.is_empty() && field.is_empty() && !quoted) {
                fields.push(std::mem::take(&mut field));
                records.push((std::mem::take(&mut fields), text[start..i].to_string()));
            }
            quoted = false;
            start = chars.peek().map_or(text.len(), |&(n, _)| n);
        } else {
            field.push(c);
        }
    }
    if in_quotes {
        return Err(failed("unterminated quoted field"));
    }
    if !(fields.is_empty() && field.is_empty() && !quoted) {
        fields.push(field);
        records.push((fields, text[start..].to_string()));
    }
    Ok(records)
}

pub struct TextDecomposer {
    split_mode: TextSplitMode,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextSplitMode {
    Paragraph,
    Sentence,
    Line,
}

impl TextDecomposer {
    pub fn new() -> Self {
        Self {
            split_mode: TextSplitMode::Paragraph,
        }
    }

    pub fn with_mode(mut self, mode: TextSplitMode) -> Self {
        self.split_mode = mode;
        self
    }
}

impl Default for TextDecomposer {
    fn default() -> Self {
        Self::new()
    }
}

impl Decomposer for TextDecomposer {
    fn kind(&self) -> TileKind {
        TileKind::Text
    }

    fn decompose(&self, input: &[u8], meta: &HashMap<String, String>) -> Result<Vec<Tile>> {
        let text = utf8(input)?;

        let source = Uuid::new_v4();
        let chunks: Vec<String> = match self.split_mode {
            TextSplitMode::Paragraph => blocks(text).iter().map(|s| s.trim().into()).collect(),
            // A simple rule: every '.', '!' or '?' ends a sentence.
            TextSplitMode::Sentence => text
                .split_inclusive(['.', '!', '?'])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            TextSplitMode::Line => text
                .lines()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
        };

        let tiles = chunks
            .into_iter()
            .enumerate()
            .map(|(i, chunk)| {
                let mut tile = Tile::new(TileKind::Text, chunk.into_bytes(), source, i as u64);
                // Inherit relevant meta
                for (k, v) in meta {
                    if k.starts_with("text_") || k == "lang" || k == "source" {
                        tile.meta.insert(k.clone(), v.clone());
                    }
                }
                tile
            })
            .collect();

        Ok(tiles)
    }

    fn can_handle(&self, input: &[u8], hint: &str) -> f64 {
        if hint == "text" || hint == "txt" {
            return 0.9;
        }
        // Check if input is valid UTF-8
        if std::str::from_utf8(input).is_ok() {
            return 0.5;
        }
        0.0
    }
}

/// Decomposes CSV data into row tiles.
pub struct CsvDecomposer {
    has_headers: bool,
    delimiter: u8,
}

impl CsvDecomposer {
    pub fn new() -> Self {
        Self {
            has_headers: true,
            delimiter: b',',
        }
    }

    pub fn with_headers(mut self, has_headers: bool) -> Self {
        self.has_headers = has_headers;
        self
    }

    pub fn with_delimiter(mut self, delimiter: u8) -> Self {
        self.delimiter = delimiter;
        self
    }
}

impl Default for CsvDecomposer {
    fn default() -> Self {
        Self::new()
    }
}

impl Decomposer for CsvDecomposer {
    fn kind(&self) -> TileKind {
        TileKind::DataRow
    }

    fn decompose(&self, input: &[u8], meta: &HashMap<String, String>) -> Result<Vec<Tile>> {
        let delimiter = self.delimiter as char;
        let mut records = parse_csv(utf8(input)?, delimiter)?.into_iter();
        let source = Uuid::new_v4();

        let headers: Option<Vec<String>> = if self.has_headers {
            records.next().map(|(fields, _)| fields)
        } else {
            None
        };
        if let Some(h) = &headers {
            let distinct: std::collections::HashSet<&String> = h.iter().collect();
            if distinct.len() != h.len() {
                return Err(failed("duplicate column name"));
            }
        }
        let columns = headers
            .as_ref()
            .map(|h| crate::assemblers::csv_line(h, delimiter));
        let mut width = headers.as_ref().map(Vec::len);

        records
            .enumerate()
            .map(|(i, (values, raw))| {
                if *width.get_or_insert(values.len()) != values.len() {
                    return Err(failed(format!("row {i} has the wrong number of fields")));
                }
                let mut tile = Tile::new(TileKind::DataRow, raw.into_bytes(), source, i as u64);
                for (j, val) in values.into_iter().enumerate() {
                    let name = headers.as_ref().map_or(j.to_string(), |h| h[j].clone());
                    tile.meta.insert(format!("col_{name}"), val);
                }
                match &columns {
                    Some(c) => tile.meta.insert("columns".into(), c.clone()),
                    None => tile.meta.insert("no_header".into(), "true".into()),
                };
                tile.meta.insert("row".to_string(), i.to_string());
                for (k, v) in meta {
                    if k.starts_with("csv_") || k == "source" {
                        tile.meta.insert(k.clone(), v.clone());
                    }
                }
                Ok(tile)
            })
            .collect()
    }

    fn can_handle(&self, input: &[u8], hint: &str) -> f64 {
        if hint == "csv" {
            return 0.95;
        }
        if let Ok(text) = std::str::from_utf8(input) {
            let first_line = text.lines().next().unwrap_or("");
            if first_line.contains(',') {
                let comma_count = first_line.matches(',').count();
                if comma_count > 0 {
                    let second_line = text.lines().nth(1).unwrap_or("");
                    if second_line.matches(',').count() == comma_count {
                        return 0.85;
                    }
                }
            }
        }
        0.0
    }
}

/// Decomposes JSON into tiles for each object/array element.
pub struct JsonDecomposer;

impl JsonDecomposer {
    pub fn new() -> Self {
        Self
    }
}

impl Default for JsonDecomposer {
    fn default() -> Self {
        Self::new()
    }
}

impl Decomposer for JsonDecomposer {
    fn kind(&self) -> TileKind {
        TileKind::StructuredData
    }

    fn decompose(&self, input: &[u8], _meta: &HashMap<String, String>) -> Result<Vec<Tile>> {
        let value: serde_json::Value = serde_json::from_slice(input)
            .map_err(|e| crate::ForgeError::DecompositionFailed(format!("invalid JSON: {e}")))?;

        let source = Uuid::new_v4();

        let tiles = match value {
            serde_json::Value::Array(arr) => arr
                .into_iter()
                .enumerate()
                .map(|(i, v)| {
                    let mut tile = Tile::new(
                        TileKind::StructuredData,
                        serde_json::to_vec(&v).unwrap_or_default(),
                        source,
                        i as u64,
                    );
                    tile.meta.insert("path".to_string(), format!("[{i}]"));
                    tile
                })
                .collect(),
            serde_json::Value::Object(map) => map
                .into_iter()
                .enumerate()
                .map(|(i, (key, v))| {
                    let mut tile = Tile::new(
                        TileKind::StructuredData,
                        serde_json::to_vec(&v).unwrap_or_default(),
                        source,
                        i as u64,
                    );
                    tile.meta.insert("key".to_string(), key.clone());
                    tile.meta.insert("path".to_string(), format!(".{key}"));
                    tile
                })
                .collect(),
            other => {
                // Single value — one tile
                vec![{
                    let mut tile = Tile::new(
                        TileKind::StructuredData,
                        serde_json::to_vec(&other).unwrap_or_default(),
                        source,
                        0,
                    );
                    tile.meta.insert("path".to_string(), "$".to_string());
                    tile
                }]
            }
        };

        Ok(tiles)
    }

    fn can_handle(&self, input: &[u8], hint: &str) -> f64 {
        if hint == "json" {
            return 0.95;
        }
        let trimmed = input
            .iter()
            .skip_while(|&&b| b == b' ' || b == b'\n' || b == b'\r');
        let first = *trimmed.clone().next().unwrap_or(&0);
        if first == b'{' || first == b'[' {
            return 0.8;
        }
        0.0
    }
}

/// Decomposes subtitle files (SRT/VTT) into tiles.
pub struct SubtitleDecomposer;

impl SubtitleDecomposer {
    pub fn new() -> Self {
        Self
    }
}

impl Default for SubtitleDecomposer {
    fn default() -> Self {
        Self::new()
    }
}

/// `HH:MM:SS,mmm`, `HH:MM:SS.mmm` or (WebVTT) `MM:SS.mmm`, in milliseconds.
fn parse_timestamp(ts: &str) -> Option<i64> {
    fn number(s: &str) -> Option<i64> {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse().ok())?
    }
    let (clock, frac) = match ts.trim().split_once([',', '.']) {
        Some((clock, frac)) if (1..=3).contains(&frac.len()) => (clock, frac),
        Some(_) => return None,
        None => (ts.trim(), "0"),
    };
    let ms = number(frac)? * 10i64.pow(3 - frac.len() as u32);
    let parts: Vec<&str> = clock.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let mut seconds = 0i64;
    for part in parts {
        seconds = seconds.checked_mul(60)?.checked_add(number(part)?)?;
    }
    seconds.checked_mul(1000)?.checked_add(ms)
}

impl Decomposer for SubtitleDecomposer {
    fn kind(&self) -> TileKind {
        TileKind::Text
    }

    fn decompose(&self, input: &[u8], meta: &HashMap<String, String>) -> Result<Vec<Tile>> {
        let source = Uuid::new_v4();
        let mut tiles = Vec::new();

        for block in blocks(utf8(input)?) {
            let lines: Vec<&str> = block.lines().collect();
            let Some(ti) = lines.iter().position(|l| l.contains("-->")) else {
                let first = lines[0].split_whitespace().next().unwrap_or("");
                if ["WEBVTT", "NOTE", "STYLE", "REGION"].contains(&first) {
                    continue;
                }
                return Err(failed(format!("text outside a cue: {:?}", lines[0])));
            };
            let bad = || failed(format!("bad timestamp line: {:?}", lines[ti]));
            let (start, rest) = lines[ti].split_once("-->").ok_or_else(bad)?;
            // Cue settings may follow the end time.
            let end = rest.split_whitespace().next().ok_or_else(bad)?;
            let start_ms = parse_timestamp(start).ok_or_else(bad)?;
            let end_ms = parse_timestamp(end).ok_or_else(bad)?;
            if end_ms < start_ms {
                return Err(bad());
            }

            let subtitle_text = lines[ti + 1..].join("\n").trim().to_string();
            let idx = tiles.len() as u64;
            let mut tile = Tile::new(TileKind::Text, subtitle_text.into_bytes(), source, idx);
            tile.meta
                .insert("start_ms".to_string(), start_ms.to_string());
            tile.meta.insert("end_ms".to_string(), end_ms.to_string());
            tile.meta
                .insert("duration_ms".to_string(), (end_ms - start_ms).to_string());
            tile.meta
                .insert("subtitle_index".to_string(), idx.to_string());
            for (k, v) in meta {
                if k.starts_with("sub_") || k == "lang" || k == "source" {
                    tile.meta.insert(k.clone(), v.clone());
                }
            }
            tiles.push(tile);
        }

        Ok(tiles)
    }

    fn can_handle(&self, input: &[u8], hint: &str) -> f64 {
        if hint == "srt" || hint == "vtt" {
            return 0.95;
        }
        if let Ok(text) = std::str::from_utf8(input) {
            if text.contains("-->") && text.contains(':') {
                return 0.7;
            }
            if text.starts_with("WEBVTT") {
                return 0.9;
            }
        }
        0.0
    }
}

/// Splits code before lines that look like definitions, when braces are
/// balanced. A line-based rule, not a parser: braces in strings are counted too.
pub struct CodeDecomposer {
    language: String,
}

/// Drop blank lines at the start and space at the end; keep indentation.
fn block_bytes(block: &str) -> Vec<u8> {
    let start = block.len() - block.trim_start().len();
    let line = block[..start].rfind('\n').map_or(0, |i| i + 1);
    block[line..].trim_end().as_bytes().to_vec()
}

impl CodeDecomposer {
    pub fn new(language: impl Into<String>) -> Self {
        Self {
            language: language.into(),
        }
    }
}

impl Decomposer for CodeDecomposer {
    fn kind(&self) -> TileKind {
        TileKind::CodeBlock
    }

    fn decompose(&self, input: &[u8], meta: &HashMap<String, String>) -> Result<Vec<Tile>> {
        let text = std::str::from_utf8(input)
            .map_err(|e| crate::ForgeError::DecompositionFailed(format!("invalid UTF-8: {e}")))?;

        let source = Uuid::new_v4();

        // Simple heuristic: split on double newlines or brace-level boundaries
        let mut tiles = Vec::new();
        let mut idx = 0u64;
        let mut current_block = String::new();
        let mut brace_depth = 0i32;
        let mut block_start_line = 0usize;
        let mut line_num = 0usize;

        for line in text.lines() {
            let trimmed = line.trim();
            line_num += 1;

            // Detect function/method/struct/class definitions
            let is_definition = trimmed.starts_with("fn ")
                || trimmed.starts_with("pub fn ")
                || trimmed.starts_with("async fn ")
                || trimmed.starts_with("pub async fn ")
                || trimmed.starts_with("def ")
                || trimmed.starts_with("class ")
                || trimmed.starts_with("function ")
                || trimmed.starts_with("pub struct ")
                || trimmed.starts_with("struct ")
                || trimmed.starts_with("impl ")
                || trimmed.starts_with("pub impl ");

            let open_braces = trimmed.matches('{').count() as i32;
            let close_braces = trimmed.matches('}').count() as i32;

            if is_definition && brace_depth == 0 && !current_block.trim().is_empty() {
                // Save previous block
                let payload = block_bytes(&current_block);
                let mut tile = Tile::new(TileKind::CodeBlock, payload, source, idx);
                tile.meta
                    .insert("language".to_string(), self.language.clone());
                tile.meta
                    .insert("start_line".to_string(), block_start_line.to_string());
                tile.meta.insert(
                    "end_line".to_string(),
                    (line_num.saturating_sub(1)).to_string(),
                );
                for (k, v) in meta {
                    if k.starts_with("code_") || k == "source" {
                        tile.meta.insert(k.clone(), v.clone());
                    }
                }
                tiles.push(tile);
                idx += 1;
                current_block.clear();
                block_start_line = line_num;
            }

            if current_block.is_empty() {
                block_start_line = line_num;
            }
            current_block.push_str(line);
            current_block.push('\n');

            brace_depth += open_braces - close_braces;

            if brace_depth <= 0 && !current_block.trim().is_empty() {
                brace_depth = 0;
            }
        }

        // Final block
        if !current_block.trim().is_empty() {
            let payload = block_bytes(&current_block);
            let mut tile = Tile::new(TileKind::CodeBlock, payload, source, idx);
            tile.meta
                .insert("language".to_string(), self.language.clone());
            tile.meta
                .insert("start_line".to_string(), block_start_line.to_string());
            tile.meta
                .insert("end_line".to_string(), line_num.to_string());
            for (k, v) in meta {
                if k.starts_with("code_") || k == "source" {
                    tile.meta.insert(k.clone(), v.clone());
                }
            }
            tiles.push(tile);
        }

        Ok(tiles)
    }

    fn can_handle(&self, input: &[u8], hint: &str) -> f64 {
        if hint == "code" || hint == "rust" || hint == "python" || hint == "js" {
            return 0.9;
        }
        if let Ok(text) = std::str::from_utf8(input) {
            if text.contains("fn ") || text.contains("def ") || text.contains("function ") {
                return 0.6;
            }
        }
        0.0
    }
}

/// Cuts raw PCM audio into chunks of a fixed duration. Metadata:
/// `sample_rate` (default 16000), `channels` (1), `bits_per_sample` (16).
/// It does not read WAV headers or compressed audio.
pub struct AudioDecomposer {
    chunk_duration_ms: u64,
}

impl AudioDecomposer {
    pub fn new(chunk_duration_ms: u64) -> Self {
        Self { chunk_duration_ms }
    }
}

impl Default for AudioDecomposer {
    fn default() -> Self {
        Self::new(1000)
    }
}

impl Decomposer for AudioDecomposer {
    fn kind(&self) -> TileKind {
        TileKind::AudioChunk
    }

    fn decompose(&self, input: &[u8], meta: &HashMap<String, String>) -> Result<Vec<Tile>> {
        let get = |key: &str, default: u32| match meta.get(key) {
            None => Ok(default),
            Some(s) => s
                .parse::<u32>()
                .ok()
                .filter(|&v| v > 0)
                .ok_or_else(|| failed(format!("bad {key}: {s:?}"))),
        };
        let rate = u128::from(get("sample_rate", 16000)?);
        let channels = get("channels", 1)? as usize;
        let bits = get("bits_per_sample", 16)?;
        if bits % 8 != 0 || bits > 64 || channels > 1024 {
            return Err(failed("unsupported sample format"));
        }
        let frame = channels * (bits / 8) as usize;
        if !input.len().is_multiple_of(frame) {
            return Err(failed("input ends inside a sample frame"));
        }
        // Frames per chunk times 1000.
        let step = rate * u128::from(self.chunk_duration_ms);
        if step < 1000 {
            return Err(failed("chunk is shorter than one sample"));
        }
        let frames = (input.len() / frame) as u128;
        let source = Uuid::new_v4();
        let mut tiles = Vec::new();
        let (mut first, mut i) = (0u128, 0u128);
        while first < frames {
            let end = ((i + 1).saturating_mul(step) / 1000).min(frames);
            let bytes = &input[first as usize * frame..end as usize * frame];
            let mut tile = Tile::new(TileKind::AudioChunk, bytes.to_vec(), source, i as u64);
            tile.meta
                .insert("start_ms".to_string(), (first * 1000 / rate).to_string());
            tile.meta.insert(
                "duration_ms".to_string(),
                ((end - first) * 1000 / rate).to_string(),
            );
            tiles.push(tile);
            first = end;
            i += 1;
        }
        Ok(tiles)
    }

    fn can_handle(&self, _input: &[u8], hint: &str) -> f64 {
        if hint == "audio" || hint == "pcm" {
            return 0.7;
        }
        0.0
    }
}

/// Wraps a whole image in one tile. It does not decode or cut the image; the
/// requested tile size is only recorded.
pub struct ImageDecomposer {
    tile_width: u32,
    tile_height: u32,
}

impl ImageDecomposer {
    pub fn new(tile_width: u32, tile_height: u32) -> Self {
        Self {
            tile_width,
            tile_height,
        }
    }
}

impl Default for ImageDecomposer {
    fn default() -> Self {
        Self::new(64, 64)
    }
}

impl Decomposer for ImageDecomposer {
    fn kind(&self) -> TileKind {
        TileKind::ImageRegion
    }

    fn decompose(&self, input: &[u8], meta: &HashMap<String, String>) -> Result<Vec<Tile>> {
        let source = Uuid::new_v4();
        let width = meta
            .get("width")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let height = meta
            .get("height")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);

        let mut tile = Tile::new(TileKind::ImageRegion, input.to_vec(), source, 0);
        tile.meta.insert(
            "requested_tile_width".to_string(),
            self.tile_width.to_string(),
        );
        tile.meta.insert(
            "requested_tile_height".to_string(),
            self.tile_height.to_string(),
        );
        if width > 0 {
            tile.meta.insert("width".to_string(), width.to_string());
        }
        if height > 0 {
            tile.meta.insert("height".to_string(), height.to_string());
        }
        tile.meta.insert("x".to_string(), "0".to_string());
        tile.meta.insert("y".to_string(), "0".to_string());

        Ok(vec![tile])
    }

    fn can_handle(&self, _input: &[u8], hint: &str) -> f64 {
        if hint == "image" || hint == "png" || hint == "jpg" || hint == "jpeg" {
            return 0.7;
        }
        0.0
    }
}

/// Decomposes sensor readings into tiles.
pub struct SensorDecomposer;

impl SensorDecomposer {
    pub fn new() -> Self {
        Self
    }
}

impl Default for SensorDecomposer {
    fn default() -> Self {
        Self::new()
    }
}

impl Decomposer for SensorDecomposer {
    fn kind(&self) -> TileKind {
        TileKind::SensorReading
    }

    fn decompose(&self, input: &[u8], meta: &HashMap<String, String>) -> Result<Vec<Tile>> {
        // Expects newline-separated readings: "timestamp,value" or just "value"
        let text = std::str::from_utf8(input)
            .map_err(|e| crate::ForgeError::DecompositionFailed(format!("invalid UTF-8: {e}")))?;

        let source = Uuid::new_v4();
        let tiles: Vec<Tile> = text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .enumerate()
            .map(|(i, line)| {
                let mut tile = Tile::new(
                    TileKind::SensorReading,
                    line.trim().as_bytes().to_vec(),
                    source,
                    i as u64,
                );
                let parts: Vec<&str> = line.splitn(2, ',').collect();
                if parts.len() == 2 {
                    tile.meta
                        .insert("timestamp".to_string(), parts[0].trim().to_string());
                    tile.meta
                        .insert("value".to_string(), parts[1].trim().to_string());
                } else {
                    tile.meta
                        .insert("value".to_string(), line.trim().to_string());
                }
                for (k, v) in meta {
                    if k.starts_with("sensor_") || k == "source" {
                        tile.meta.insert(k.clone(), v.clone());
                    }
                }
                tile
            })
            .collect();

        Ok(tiles)
    }

    fn can_handle(&self, _input: &[u8], hint: &str) -> f64 {
        if hint == "sensor" || hint == "telemetry" || hint == "readings" {
            return 0.8;
        }
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_decomposer_paragraph() {
        let dec = TextDecomposer::new();
        let input = b"First paragraph.\n\nSecond paragraph.\n\nThird paragraph.";
        let tiles = dec.decompose(input, &HashMap::new()).unwrap();
        assert_eq!(tiles.len(), 3);
        assert_eq!(tiles[0].payload_as_string(), Some("First paragraph."));
        assert_eq!(tiles[1].payload_as_string(), Some("Second paragraph."));
    }

    #[test]
    fn text_decomposer_sentence() {
        let dec = TextDecomposer::new().with_mode(TextSplitMode::Sentence);
        let input = b"Hello world. How are you? Fine!";
        let tiles = dec.decompose(input, &HashMap::new()).unwrap();
        assert_eq!(tiles.len(), 3);
    }

    #[test]
    fn text_decomposer_empty() {
        let dec = TextDecomposer::new();
        let tiles = dec.decompose(b"", &HashMap::new()).unwrap();
        assert!(tiles.is_empty());
    }

    #[test]
    fn csv_decomposer_basic() {
        let dec = CsvDecomposer::new();
        let input = b"name,age\nalice,30\nbob,25";
        let tiles = dec.decompose(input, &HashMap::new()).unwrap();
        assert_eq!(tiles.len(), 2);
        assert_eq!(tiles[0].meta_get("col_name"), Some("alice"));
        assert_eq!(tiles[0].meta_get("col_age"), Some("30"));
        assert_eq!(tiles[1].meta_get("col_name"), Some("bob"));
    }

    #[test]
    fn csv_decomposer_confidence() {
        let dec = CsvDecomposer::new();
        assert!(dec.can_handle(b"a,b\nc,d", "") > 0.5);
        assert!(dec.can_handle(b"hello world", "text") < 0.1);
    }

    #[test]
    fn json_decomposer_array() {
        let dec = JsonDecomposer::new();
        let input = br#"[{"name":"a"},{"name":"b"}]"#;
        let tiles = dec.decompose(input, &HashMap::new()).unwrap();
        assert_eq!(tiles.len(), 2);
        assert_eq!(tiles[0].meta_get("path"), Some("[0]"));
    }

    #[test]
    fn json_decomposer_object() {
        let dec = JsonDecomposer::new();
        let input = br#"{"x":1,"y":2}"#;
        let tiles = dec.decompose(input, &HashMap::new()).unwrap();
        assert_eq!(tiles.len(), 2);
    }

    #[test]
    fn json_decomposer_invalid() {
        let dec = JsonDecomposer::new();
        let result = dec.decompose(b"not json", &HashMap::new());
        assert!(result.is_err());
    }

    #[test]
    fn subtitle_decomposer_srt() {
        let dec = SubtitleDecomposer::new();
        let input = b"1\n00:00:01,000 --> 00:00:04,000\nHello world\n\n2\n00:00:05,000 --> 00:00:08,000\nHow are you?";
        let tiles = dec.decompose(input, &HashMap::new()).unwrap();
        assert_eq!(tiles.len(), 2);
        assert_eq!(tiles[0].payload_as_string(), Some("Hello world"));
        assert_eq!(tiles[0].meta_get("start_ms"), Some("1000"));
        assert_eq!(tiles[0].meta_get("end_ms"), Some("4000"));
        assert_eq!(tiles[1].payload_as_string(), Some("How are you?"));
    }

    #[test]
    fn subtitle_decomposer_vtt() {
        let dec = SubtitleDecomposer::new();
        let input = b"WEBVTT\n\n00:00:01.000 --> 00:00:03.000\nHello";
        let tiles = dec.decompose(input, &HashMap::new()).unwrap();
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].payload_as_string(), Some("Hello"));
    }

    #[test]
    fn code_decomposer_rust() {
        let dec = CodeDecomposer::new("rust");
        let input = b"fn main() {\n    println!(\"hello\");\n}\n\nfn other() {\n    42\n}";
        let tiles = dec.decompose(input, &HashMap::new()).unwrap();
        assert!(!tiles.is_empty());
        assert_eq!(tiles[0].meta_get("language"), Some("rust"));
    }

    #[test]
    fn sensor_decomposer() {
        let dec = SensorDecomposer::new();
        let input = b"1000,23.5\n2000,24.0\n3000,22.1";
        let tiles = dec.decompose(input, &HashMap::new()).unwrap();
        assert_eq!(tiles.len(), 3);
        assert_eq!(tiles[0].meta_get("timestamp"), Some("1000"));
        assert_eq!(tiles[0].meta_get("value"), Some("23.5"));
    }

    #[test]
    fn audio_decomposer_placeholder() {
        let dec = AudioDecomposer::new(500);
        let input = vec![0u8; 100];
        let tiles = dec.decompose(&input, &HashMap::new()).unwrap();
        assert!(!tiles.is_empty());
        assert_eq!(tiles[0].kind, TileKind::AudioChunk);
    }

    #[test]
    fn image_decomposer_placeholder() {
        let dec = ImageDecomposer::new(32, 32);
        let input = vec![0u8; 100];
        let tiles = dec.decompose(&input, &HashMap::new()).unwrap();
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].kind, TileKind::ImageRegion);
    }
}
