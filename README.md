# forge-flux

**Generalized input decomposition for agent pipelines.**

```text
Input → Decomposer → Tiles → Agent Transform → Tiles → Assembler → Output
```

## The Idea

SubForge decomposed media into subtitle tiles through a pipeline: extract → transcribe → translate → mux. **ForgeFlux generalizes this concept**: ANY input gets decomposed into tiles that agents can read, transform, and reassemble.

A **tile** is the atomic unit of agent work. It's what gets posted as a tick, read by agents, and transformed algorithmically.

## The Math is Conservation

Every tile carries a **conservation ratio** (CR), a number you or a transform set. `Transform::conservation_ratio` compares sizes (bytes only, not information):

```text
CR(tiles_out) = Σ |payload_out| / Σ |payload_in|
```

## Quick Start

```rust
use forge_flux::*;
use std::collections::HashMap;

// Build a pipeline
let mut pipeline = ForgePipeline::new(
    Box::new(decomposers::TextDecomposer::new()),
    Box::new(assemblers::TextAssembler::new()),
);

// Add transforms
pipeline.add_transform(Box::new(transforms::SortTransform::new(|a, b| {
    a.payload.cmp(&b.payload)
})));

// Run it
let output = pipeline.run(b"cherry\n\napple\n\nbanana", HashMap::new()).unwrap();
assert_eq!(String::from_utf8(output).unwrap(), "apple\n\nbanana\n\ncherry");
```

## Tile

```text
pub struct Tile {
    pub kind: TileKind,        // Text, AudioChunk, ImageRegion, DataRow, ...
    pub payload: Vec<u8>,      // The actual data
    pub meta: HashMap<String, String>,  // Metadata
    pub id: Uuid,              // Tracking ID
    pub source: Uuid,          // Source input
    pub index: u64,            // Position in sequence
    pub cr: f64,               // Conservation ratio
}
```

## Built-in Decomposers

| Decomposer | Input | Tile Kind |
|---|---|---|
| `TextDecomposer` | Text files | `Text` |
| `CsvDecomposer` | CSV data | `DataRow` |
| `JsonDecomposer` | JSON | `StructuredData` |
| `SubtitleDecomposer` | SRT/VTT | `Text` |
| `CodeDecomposer` | Source code | `CodeBlock` |
| `AudioDecomposer` | Raw PCM audio | `AudioChunk` |
| `ImageDecomposer` | Images (one tile, not cut) | `ImageRegion` |
| `SensorDecomposer` | Sensor data | `SensorReading` |

## Built-in Transforms

| Transform | What it does |
|---|---|
| `TranslateTransform` | Not supported: returns an error |
| `SummarizeTransform` | Merges tiles (does not summarize) |
| `FilterTransform` | Removes tiles matching predicate |
| `SortTransform` | Reorders tiles |
| `MapTransform` | Applies function to each tile |
| `ConservationTransform` | Flags tiles below a CR threshold |
| `FluxTransform` | Converts between TileKinds |

## Built-in Assemblers

| Assembler | Output |
|---|---|
| `TextAssembler` | Text document |
| `CsvAssembler` | CSV |
| `JsonAssembler` | JSON array/object |
| `SubtitleAssembler` | SRT or VTT |
| `CustomAssembler` | User-defined |

## A2A Integration

`ForgeTick` is a message type for A2A (agent-to-agent) protocols. The pipeline does not send ticks; you record them.

```text
pub struct ForgeTick {
    pub pipeline_id: Uuid,
    pub stage: String,       // "decompose", "transform", "assemble"
    pub tiles_in: u64,
    pub tiles_out: u64,
    pub cr: f64,
    pub timestamp: i64,
}
```

## External Memory

Tiles can be stored and retrieved via the `TileMemory` trait:

```rust
use forge_flux::memory::{InMemoryTileMemory, TileMemory};
use forge_flux::{Tile, TileKind};

let tiles = [Tile::new(TileKind::Text, b"hello".to_vec(), Default::default(), 0)];
let memory = InMemoryTileMemory::new();
let ids = memory.store(&tiles).unwrap();
let retrieved = memory.retrieve(&ids).unwrap();
let results = memory.search("hello", Some(TileKind::Text), 10).unwrap();
```

## The SubForge Pattern

The original use case, subtitle translation, is a short pipeline. Bring your own translator:

```rust
use forge_flux::assemblers::{SubtitleAssembler, SubtitleFormat};
use forge_flux::*;

let mut p = ForgePipeline::new(
    Box::new(decomposers::SubtitleDecomposer::new()),
    Box::new(SubtitleAssembler::new(SubtitleFormat::Srt)),
);
p.add_transform(Box::new(transforms::MapTransform::new(|tile| {
    // call your translator here
    tile.payload.clone()
})));
let srt = b"1\n00:00:01,000 --> 00:00:04,000\nHello";
let output = p.run(srt, Default::default()).unwrap();
```

## Dependencies

- `serde` + `serde_json` — serialization
- `uuid` — tile/pipeline identification

That's it. Zero heavy dependencies.

## Install

```sh
cargo add forge-flux
```

## Version history

See crates.io. Changes are in `CHANGELOG.md`.

## License

MIT
