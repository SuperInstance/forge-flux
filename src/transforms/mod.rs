use crate::{ForgeError, Result, Tile, Transform};

/// Translation is not built in: this returns an error, so that untranslated
/// tiles are never marked as translated. Use [`MapTransform`] to call your own
/// translator.
pub struct TranslateTransform {
    target_lang: String,
}

impl TranslateTransform {
    pub fn new(target_lang: impl Into<String>) -> Self {
        Self {
            target_lang: target_lang.into(),
        }
    }
}

impl Transform for TranslateTransform {
    fn name(&self) -> &str {
        "translate"
    }

    fn transform(&self, _tiles: Vec<Tile>) -> Result<Vec<Tile>> {
        Err(ForgeError::TransformFailed(format!(
            "translation to {:?} is not supported",
            self.target_lang
        )))
    }
}

/// Merges consecutive tiles into fewer ones. Nothing is shortened or
/// summarized. Metadata is kept where all merged tiles agree.
pub struct SummarizeTransform {
    ratio: f64, // target ratio of output tiles to input tiles
}

impl SummarizeTransform {
    pub fn new(ratio: f64) -> Self {
        Self {
            ratio: ratio.clamp(0.01, 1.0),
        }
    }
}

impl Transform for SummarizeTransform {
    fn name(&self) -> &str {
        "summarize"
    }

    fn transform(&self, tiles: Vec<Tile>) -> Result<Vec<Tile>> {
        if self.ratio.is_nan() {
            return Err(ForgeError::TransformFailed("ratio is NaN".into()));
        }
        if tiles.is_empty() {
            return Ok(tiles);
        }

        let target_count = ((tiles.len() as f64) * self.ratio).ceil() as usize;
        let chunk_size = tiles.len().div_ceil(target_count.max(1));

        Ok(tiles
            .chunks(chunk_size)
            .enumerate()
            .map(|(i, chunk)| {
                let payloads: Vec<&[u8]> = chunk.iter().map(|t| t.payload.as_slice()).collect();
                let first = &chunk[0];
                let mut tile = Tile::new(
                    first.kind.clone(),
                    payloads.join(&b'\n'),
                    first.source,
                    i as u64,
                );
                tile.meta = first.meta.clone();
                tile.meta
                    .retain(|k, v| chunk.iter().all(|t| t.meta.get(k) == Some(v)));
                for (key, from) in [("start_ms", first), ("end_ms", &chunk[chunk.len() - 1])] {
                    if let Some(v) = from.meta.get(key) {
                        tile.meta.insert(key.to_string(), v.clone());
                    }
                }
                tile.meta
                    .insert("summarized_from".to_string(), chunk.len().to_string());
                tile.cr = chunk.iter().map(|t| t.cr).fold(f64::INFINITY, |a, b| {
                    if a.is_nan() || b.is_nan() {
                        f64::NAN
                    } else {
                        a.min(b)
                    }
                });
                tile
            })
            .collect())
    }
}

/// Filter transform — removes tiles matching a predicate.
pub struct FilterTransform {
    predicate: Box<dyn Fn(&Tile) -> bool + Send + Sync>,
}

impl FilterTransform {
    pub fn new(predicate: impl Fn(&Tile) -> bool + Send + Sync + 'static) -> Self {
        Self {
            predicate: Box::new(predicate),
        }
    }
}

impl Transform for FilterTransform {
    fn name(&self) -> &str {
        "filter"
    }

    fn transform(&self, tiles: Vec<Tile>) -> Result<Vec<Tile>> {
        let filtered: Vec<Tile> = tiles
            .into_iter()
            .filter(|t| (self.predicate)(t))
            .enumerate()
            .map(|(i, mut t)| {
                t.index = i as u64;
                t
            })
            .collect();
        Ok(filtered)
    }
}

#[allow(clippy::type_complexity)]
/// Sort transform — reorders tiles using a comparator.
pub struct SortTransform {
    compare: Box<dyn Fn(&Tile, &Tile) -> std::cmp::Ordering + Send + Sync>,
}

impl SortTransform {
    pub fn new(
        compare: impl Fn(&Tile, &Tile) -> std::cmp::Ordering + Send + Sync + 'static,
    ) -> Self {
        Self {
            compare: Box::new(compare),
        }
    }
}

impl Transform for SortTransform {
    fn name(&self) -> &str {
        "sort"
    }

    fn transform(&self, mut tiles: Vec<Tile>) -> Result<Vec<Tile>> {
        tiles.sort_by(|a, b| (self.compare)(a, b));
        for (i, tile) in tiles.iter_mut().enumerate() {
            tile.index = i as u64;
        }
        Ok(tiles)
    }
}

/// Map transform — applies a function to each tile's payload.
#[allow(clippy::type_complexity)]
pub struct MapTransform {
    f: Box<dyn Fn(&Tile) -> Vec<u8> + Send + Sync>,
}

impl MapTransform {
    pub fn new(f: impl Fn(&Tile) -> Vec<u8> + Send + Sync + 'static) -> Self {
        Self { f: Box::new(f) }
    }
}

impl Transform for MapTransform {
    fn name(&self) -> &str {
        "map"
    }

    fn transform(&self, tiles: Vec<Tile>) -> Result<Vec<Tile>> {
        tiles
            .into_iter()
            .map(|mut tile| {
                tile.payload = (self.f)(&tile);
                Ok(tile)
            })
            .collect()
    }
}

/// Conservation transform — verifies CR and enforces minimum.
pub struct ConservationTransform {
    min_cr: f64,
}

impl ConservationTransform {
    pub fn new(min_cr: f64) -> Self {
        Self {
            min_cr: min_cr.clamp(0.0, 1.0),
        }
    }
}

impl Transform for ConservationTransform {
    fn name(&self) -> &str {
        "conservation"
    }

    fn transform(&self, mut tiles: Vec<Tile>) -> Result<Vec<Tile>> {
        if self.min_cr.is_nan() {
            return Err(ForgeError::TransformFailed("minimum CR is NaN".into()));
        }
        for tile in &mut tiles {
            if tile.cr.is_nan() || tile.cr < self.min_cr {
                tile.meta.insert(
                    "conservation_warning".to_string(),
                    format!("CR {:.3} below minimum {:.3}", tile.cr, self.min_cr),
                );
            }
            tile.meta
                .insert("conservation_checked".to_string(), "true".to_string());
        }
        Ok(tiles)
    }

    /// Mean CR of the output; NaN ("not known") without tiles.
    fn conservation_ratio(&self, _input: &[Tile], output: &[Tile]) -> f64 {
        output.iter().map(|t| t.cr).sum::<f64>() / output.len() as f64
    }
}

/// Flux transform — converts tiles between TileKinds.
pub struct FluxTransform {
    source_kind: crate::TileKind,
    target_kind: crate::TileKind,
}

impl FluxTransform {
    pub fn new(source_kind: crate::TileKind, target_kind: crate::TileKind) -> Self {
        Self {
            source_kind,
            target_kind,
        }
    }
}

impl Transform for FluxTransform {
    fn name(&self) -> &str {
        "flux"
    }

    fn transform(&self, mut tiles: Vec<Tile>) -> Result<Vec<Tile>> {
        for tile in &mut tiles {
            if tile.kind == self.source_kind {
                tile.kind = self.target_kind.clone();
                tile.meta
                    .insert("flux_from".to_string(), self.source_kind.to_string());
                tile.meta
                    .insert("flux_to".to_string(), self.target_kind.to_string());
            }
        }
        Ok(tiles)
    }
}
