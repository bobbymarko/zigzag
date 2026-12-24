//! With StitchLetter's model, where there is one. (It has a license of its
//! own and isn't in the public source: see docs/development.md.)
use zigzag_letters::Engine;

fn model() -> Option<Vec<u8>> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../letters/stitchletter.onnx")).ok()
}

fn load(file: &[u8], name: &str) -> anyhow::Result<Engine> {
    let path = std::env::temp_dir().join(format!("zigzag-letters-{}-{name}.onnx", std::process::id()));
    std::fs::write(&path, file)?;
    let engine = Engine::load(&path);
    let _ = std::fs::remove_file(path);
    engine
}

/// An L and an I sewn as satin, 20 mm tall: enough to run the model.
fn li() -> Vec<(i32, i32, u8)> {
    let mut out: Vec<(i32, i32, u8)> = Vec::new();
    let mut bar = |x: i32, y: i32, w: i32, h: i32| {
        for (i, k) in (0..h).step_by(4).enumerate() {
            let gap = u8::from(i == 0 && !out.is_empty());
            out.push((x + if i % 2 == 0 { 0 } else { w }, y + k, gap));
        }
    };
    bar(0, 0, 30, 200);
    bar(30, 170, 60, 30);
    bar(130, 0, 30, 200);
    out
}

#[test]
fn it_reads_nothing_wrong_in_nothing() {
    let Some(file) = model() else { return };
    let mut engine = load(&file, "whole").unwrap();
    assert!(engine.read(&[]).map_or(true, |l| l.is_empty()));
    assert!(engine.read(&[(0, 0, 0)]).map_or(true, |l| l.is_empty()));
    let points = li();
    for line in engine.read(&points).unwrap() {
        assert!(!line.guesses.is_empty() && line.points.iter().all(|r| r.end <= points.len()));
    }
}

/// A download cut short, or a disk gone wrong: no words, and no crash.
#[test]
fn a_damaged_model_is_an_error() {
    let Some(file) = model() else { return };
    assert!(load(b"", "empty").is_err() && load(b"not a model", "text").is_err());
    let points = li();
    let mut seed = 7u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for i in 0..60 {
        let mut bad = file.clone();
        if i % 4 == 0 {
            bad.truncate(next(file.len()));
        } else {
            // (Mostly at the end, where the steps are, not the numbers.)
            let at = if i % 2 == 0 { next(file.len()) } else { file.len() - 1 - next(9000) };
            bad[at] = next(256) as u8;
        }
        if let Ok(mut engine) = load(&bad, &i.to_string()) {
            let _ = engine.read(&points);
        }
    }
}
