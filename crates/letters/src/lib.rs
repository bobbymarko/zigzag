//! Reads lettering from a design's needle points with StitchLetter, a small
//! model that runs on this computer: nothing is sent anywhere. `reader.rs`
//! and `assisted.rs` are its own reader (4.33), kept as they came; the model
//! is a file of its own beside the app, under its own license.

mod assisted;
#[cfg(all(target_vendor = "apple", not(feature = "tract")))]
mod net;
#[cfg(any(not(target_vendor = "apple"), feature = "tract"))]
#[path = "net_tract.rs"]
mod net;
// (Some of what it measures is only for its own tools.)
#[allow(dead_code)]
mod reader;

use anyhow::{ensure, Result};
use net::Net;
use serde_json::Value;
use std::ops::Range;
use std::path::Path;

/// How tall a picture of a line is, in pixels.
const HEIGHT: usize = 48;

/// Numbers in a row, and how they're laid out.
#[derive(Clone)]
struct Array {
    shape: Vec<usize>,
    data: Vec<f32>,
}

/// A line of text read from needle points.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// What it says, the likeliest first.
    pub guesses: Vec<String>,
    /// Its baseline from start to end, in the points' units.
    pub baseline: Vec<[f64; 2]>,
    /// Which of the points its letters are.
    pub points: Vec<Range<usize>>,
}

/// The model, ready to read.
pub struct Engine {
    net: Net,
}

impl Engine {
    pub fn load(path: &Path) -> Result<Self> {
        Ok(Self { net: Net::load(std::fs::read(path)?)? })
    }

    /// The lines of text among needle points: x and y in 0.1 mm (right and
    /// down), and what's before each one. 0: a stitch; 1: a jump or a trim;
    /// 4: another thread.
    pub fn read(&mut self, points: &[(i32, i32, u8)]) -> Result<Vec<Line>> {
        let read = assisted::read(self, points).map_err(anyhow::Error::msg)?;
        Ok(read["lines"].as_array().into_iter().flatten().filter_map(|l| line(l, points.len())).collect())
    }

    fn run(&mut self, pixels: &[f32]) -> Result<Vec<f32>> {
        ensure!(pixels.len() % HEIGHT == 0, "Invalid crop height");
        let width = pixels.len() / HEIGHT;
        ensure!(matches!(width, 96 | 128 | 192 | 256 | 384 | 512 | 768), "Invalid crop width {width}");
        let outputs = self.net.run(width, pixels)?;
        ensure!(outputs.len() == 10, "Expected ten outputs");
        let output = &outputs[0];
        ensure!(
            output.shape == [1, 176, 1, width / 4],
            "Unexpected shape {:?}",
            output.shape
        );
        let logits = output.data.as_slice();
        ensure!(
            logits.iter().all(|x| x.is_finite()),
            "Non-finite model output"
        );
        // Retain the original artwork evidence in addition to the new score.
        // Both use the same convolution features in one model evaluation.
        let hidden = &outputs[1];
        let steps = width / 4;
        ensure!(
            hidden.shape == [1, 4, 1, steps],
            "Unexpected feature tensor"
        );
        let activations = hidden.data.as_slice();
        let mut result = Vec::with_capacity(259 * steps + 719);
        result.extend_from_slice(logits);
        for t in 0..steps {
            let prior: f32 = (0..4).map(|k| activations[k * steps + t]).sum();
            ensure!(prior.is_finite(), "Non-finite feature");
            // Restore the shared contribution to the artwork score.
            result[174 * steps + t] += prior;
            result.push(prior);
        }
        let caps = &outputs[2];
        ensure!(
            caps.shape == [1, 5, 1, steps],
            "Unexpected secondary scores"
        );
        let onset = caps.data.as_slice();
        ensure!(
            onset.iter().all(|x| x.is_finite()),
            "Non-finite onset score"
        );
        result.extend_from_slice(onset);
        let case = &outputs[3];
        ensure!(case.shape == [1, 1, 6, steps], "Unexpected case map");
        let map = case.data.as_slice();
        ensure!(map.iter().all(|t| t.is_finite()), "Non-finite case score");
        for t in 0..steps {
            result.push((map[t] + map[steps + t] + map[2 * steps + t]) / 3.);
        }
        for (index, channels) in [(4, 5), (5, 4)] {
            ensure!(
                outputs[index].shape == [1, channels, 1, steps],
                "Unexpected artwork evidence shape"
            );
            let block = outputs[index].data.as_slice();
            ensure!(
                block.iter().all(|v| v.is_finite()),
                "Invalid artwork evidence"
            );
            result.extend_from_slice(&block[..(channels - 2) * steps]);
        }
        // Keep the five existing artwork channels contiguous.
        for index in [4, 5] {
            let block = outputs[index].data.as_slice();
            result.extend_from_slice(&block[block.len() - 2 * steps..]);
        }
        ensure!(
            outputs[7].shape == [1, 12, 1, steps],
            "Unexpected stroke correction shape"
        );
        let stroke = outputs[7].data.as_slice();
        ensure!(
            stroke.iter().all(|v| v.is_finite()),
            "Non-finite visual correction"
        );
        result.extend_from_slice(stroke);
        ensure!(
            outputs[8].shape == [1, 1, 1, steps],
            "Unexpected flow tensor"
        );
        let flow = outputs[8].data.as_slice();
        ensure!(flow.iter().all(|t| t.is_finite()), "Non-finite flow score");
        result.extend_from_slice(flow);
        ensure!(
            outputs[9].shape == [1, 54, 1, steps],
            "Invalid script correction tensor"
        );
        let residual = outputs[9].data.as_slice();
        ensure!(
            residual.iter().all(|x| x.is_finite()),
            "Nonfinite script correction"
        );
        result.extend_from_slice(residual);
        ensure!(outputs[6].shape == [719], "Unexpected ranking parameters");
        let pairs = outputs[6].data.as_slice();
        result.extend(pairs.iter().copied());
        Ok(result)
    }

    pub(crate) fn raw_read_needles(&mut self, points: &[(i32, i32, u8)]) -> Result<Value> {
        ensure!(
            points.len() <= 2_000_000,
            "More than two million needle points"
        );
        ensure!(
            points
                .iter()
                .all(|&(x, y, flags)| x.unsigned_abs() <= 1_000_000
                    && y.unsigned_abs() <= 1_000_000
                    && flags <= 7),
            "Invalid needle coordinate or gap flags"
        );
        reader::read_needles(points, &mut |pixels| {
            self.run(pixels).map_err(|e| format!("{e:#}"))
        })
        .map_err(anyhow::Error::msg)
    }
}

/// A line as the reader writes it down.
fn line(l: &Value, points: usize) -> Option<Line> {
    let mut guesses: Vec<String> = Vec::new();
    let others = l["top3"].as_array().into_iter().flatten().map(|t| &t["text"]);
    for text in std::iter::once(&l["text"]).chain(others).filter_map(Value::as_str) {
        if !guesses.iter().any(|g| g == text) {
            guesses.push(text.into());
        }
    }
    let baseline: Vec<[f64; 2]> = l["baseline"]["points_mm"]
        .as_array()?
        .iter()
        .filter_map(|p| Some([p[0].as_f64()? * 10.0, p[1].as_f64()? * 10.0]))
        .collect();
    let sewn = |r: &Value| Some(r[0].as_u64()? as usize..r[1].as_u64()? as usize);
    let of: Vec<Range<usize>> = l["letters"]
        .as_array()?
        .iter()
        .flat_map(|c| c["stitches"].as_array().into_iter().flatten().filter_map(sewn))
        .filter(|r| r.start < r.end && r.end <= points)
        .collect();
    (!guesses.is_empty() && baseline.len() > 1 && !of.is_empty()).then(|| Line {
        guesses,
        baseline,
        points: of,
    })
}
