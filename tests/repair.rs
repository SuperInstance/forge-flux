use std::collections::HashMap;

use forge_flux::assemblers::*;
use forge_flux::decomposers::*;
use forge_flux::transforms::*;
use forge_flux::*;

fn none() -> HashMap<String, String> {
    HashMap::new()
}

#[test]
fn translate_does_not_claim_success() {
    let t = TextDecomposer::new().decompose(b"hi", &none()).unwrap();
    assert!(TranslateTransform::new("es").transform(t).is_err());
}

#[test]
fn csv_round_trips_random_tables() {
    let alphabet = ['a', ',', '"', '\n', '\r', ' ', 'é'];
    let mut s = 5u64;
    let mut next = move |n: u64| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % n
    };
    // The plain oracle: quote every field.
    let write = |rows: &[Vec<String>]| {
        rows.iter()
            .map(|r| {
                let f: Vec<String> = r
                    .iter()
                    .map(|v| format!("\"{}\"", v.replace('"', "\"\"")))
                    .collect();
                f.join(",") + "\n"
            })
            .collect::<String>()
    };
    for _ in 0..3000 {
        let width = 1 + next(4) as usize;
        let mut rows = vec![(0..width)
            .rev()
            .map(|i| format!("h{i}"))
            .collect::<Vec<_>>()];
        for _ in 0..1 + next(4) {
            let row = (0..width)
                .map(|_| (0..next(5)).map(|_| alphabet[next(7) as usize]).collect())
                .collect();
            rows.push(row);
        }
        let dec = CsvDecomposer::new();
        let tiles = dec.decompose(write(&rows).as_bytes(), &none()).unwrap();
        let out = CsvAssembler::new().assemble(&tiles).unwrap();
        let again = dec.decompose(&out, &none()).unwrap();
        assert_eq!(again.len(), rows.len() - 1);
        for (tile, row) in again.iter().zip(&rows[1..]) {
            for (name, value) in rows[0].iter().zip(row) {
                assert_eq!(tile.meta_get(&format!("col_{name}")), Some(value.as_str()));
            }
        }
        let header = String::from_utf8(out).unwrap();
        assert!(header.starts_with(&(rows[0].join(",") + "\n")));
    }
}

#[test]
fn subtitles() {
    let dec = SubtitleDecomposer::new();
    let crlf = b"1\r\n00:00:01,000 --> 00:00:02,000\r\nA\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\nB\r\n";
    assert_eq!(dec.decompose(crlf, &none()).unwrap().len(), 2);
    let short = b"WEBVTT\n\n00:01.500 --> 00:02.000 align:start\nA";
    let tiles = dec.decompose(short, &none()).unwrap();
    assert_eq!(tiles[0].meta_get("start_ms"), Some("1500"));
    assert_eq!(tiles[0].meta_get("end_ms"), Some("2000"));
    for bad in [
        "00:00:xx --> 00:00:02,000\nA",
        "9223372036854775807:00:00 --> 00:00:02,000\nA",
    ] {
        assert!(dec.decompose(bad.as_bytes(), &none()).is_err());
    }
}

#[test]
fn audio_chunks_cover_their_duration() {
    let meta = HashMap::from([("sample_rate".to_string(), "11025".to_string())]);
    let tiles = AudioDecomposer::new(100)
        .decompose(&vec![0; 22050], &meta)
        .unwrap();
    assert_eq!(tiles.len(), 10);
    assert_eq!(tiles.iter().map(|t| t.payload.len()).sum::<usize>(), 22050);
    assert!(AudioDecomposer::new(u64::MAX)
        .decompose(&[0; 4], &meta)
        .is_ok());
    assert!(AudioDecomposer::new(0).decompose(&[0; 4], &meta).is_err());
}

#[test]
fn nothing_passes_or_vanishes_silently() {
    let tile = |p: &[u8]| Tile::new(TileKind::Text, p.to_vec(), Default::default(), 0);
    assert!(TextAssembler::new().assemble(&[tile(&[0xff])]).is_err());
    assert!(JsonAssembler::new()
        .as_object()
        .assemble(&[tile(b"1"), tile(b"2")])
        .is_err());

    let checked = ConservationTransform::new(0.5)
        .transform(vec![tile(b"a").with_cr(f64::NAN)])
        .unwrap();
    assert!(checked[0].meta_get("conservation_warning").is_some());
    let saved = serde_json::to_string(&checked[0]).unwrap();
    assert!(serde_json::from_str::<Tile>(&saved).unwrap().cr.is_nan());
    assert!(a2a::TickCollector::new().overall_cr().is_nan());

    let merged = SummarizeTransform::new(0.5)
        .transform(vec![tile(b"a"), tile(b"b")])
        .unwrap();
    assert_eq!(merged[0].payload, b"a\nb");
}

#[test]
fn crlf_paragraphs_and_indentation() {
    let tiles = TextDecomposer::new()
        .decompose(b"a\r\n\r\nb", &none())
        .unwrap();
    assert_eq!(tiles.len(), 2);
    let tiles = CodeDecomposer::new("python")
        .decompose(b"class A:\n    def f(self):\n        pass\n", &none())
        .unwrap();
    assert_eq!(
        tiles[1].payload_as_string(),
        Some("    def f(self):\n        pass")
    );
}
