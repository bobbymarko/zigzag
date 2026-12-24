//! Runs StitchLetter's model on a Mac, and nothing else: convolutions, sums
//! and Relu, read straight from its ONNX file. All the work is in one matrix
//! product a convolution, and the system has a fast one (Accelerate).
//! Anything else a file asks for is an error, never a guess.

use crate::{Array, HEIGHT};
use anyhow::{anyhow, bail, ensure, Context, Result};
use std::collections::HashMap;

enum Step {
    Conv { x: usize, filters: usize, bias: Option<usize>, stride: [usize; 2], pads: [usize; 4] },
    Add(usize, usize),
    Relu(usize),
}

pub(crate) struct Net {
    /// What's done in order, and which value each makes.
    steps: Vec<(Step, usize)>,
    /// The values that are in the file. (The others are made as it runs.)
    fixed: Vec<Option<Array>>,
    input: usize,
    outputs: Vec<usize>,
    /// The last step that reads each value: it can go after that.
    last: Vec<usize>,
}

impl Net {
    pub fn load(file: Vec<u8>) -> Result<Net> {
        let graph = fields(parts(&fields(&file)?, 7).last().context("Not a model file")?)?;
        let mut names: HashMap<String, usize> = HashMap::new();
        let mut fixed: Vec<Option<Array>> = Vec::new();
        for t in parts(&graph, 5) {
            let (name, a) = tensor(t)?;
            names.insert(name, fixed.len());
            fixed.push(Some(a));
        }
        let mut given = Vec::new();
        for i in parts(&graph, 11) {
            given.push(text(&fields(i)?, 1)?);
        }
        given.retain(|n| !names.contains_key(n));
        ensure!(given.len() == 1, "The model needs one picture to read");
        let input = fixed.len();
        names.insert(given.remove(0), input);
        fixed.push(None);
        let mut steps = Vec::new();
        for n in parts(&graph, 1) {
            let n = fields(n)?;
            let op = text(&n, 4)?;
            let from = texts(&n, 1)?
                .iter()
                .map(|i| names.get(i).copied().with_context(|| format!("{i} is used before it's made")))
                .collect::<Result<Vec<usize>>>()?;
            let known = |i: usize| from.get(i).and_then(|&v| fixed[v].as_ref());
            let mut made = None;
            let step = match (op.as_str(), from.len()) {
                // (Numbers kept small in the file, put back together.)
                ("Cast", 1) if known(0).is_some() => {
                    let to = parts(&n, 5).into_iter().map(fields).collect::<Result<Vec<_>>>()?;
                    ensure!(to.len() == 1 && ints(&to[0], 3)? == [1], "Cast to this isn't supported");
                    made = known(0).cloned();
                    None
                }
                ("Mul" | "Add", 2) if known(0).is_some() && known(1).is_some() => {
                    made = Some(joined(known(0).unwrap(), known(1).unwrap(), op == "Mul")?);
                    None
                }
                ("Add", 2) if known(0).is_none() && known(1).is_none() => Some(Step::Add(from[0], from[1])),
                ("Relu", 1) if known(0).is_none() => Some(Step::Relu(from[0])),
                ("Conv", 2 | 3) if known(0).is_none() => {
                    let filters = &known(1).context("Conv without filters")?.shape;
                    ensure!(filters.len() == 4, "Conv filters of an odd size");
                    if from.len() == 3 {
                        ensure!(known(2).is_some_and(|b| b.shape == filters[..1]), "Conv bias of an odd size");
                    }
                    let (stride, pads) = conv_settings(&n, &filters[2..])?;
                    Some(Step::Conv { x: from[0], filters: from[1], bias: from.get(2).copied(), stride, pads })
                }
                _ => bail!("{op} isn't supported"),
            };
            let out = fixed.len();
            steps.extend(step.map(|s| (s, out)));
            names.insert(text(&n, 2)?, out);
            fixed.push(made);
        }
        let mut outputs = Vec::new();
        for o in parts(&graph, 12) {
            let name = text(&fields(o)?, 1)?;
            outputs.push(*names.get(&name).with_context(|| format!("{name} is never made"))?);
        }
        let mut last = vec![0; fixed.len()];
        for (i, (s, _)) in steps.iter().enumerate() {
            for v in s.reads() {
                last[v] = i;
            }
        }
        for &o in &outputs {
            last[o] = usize::MAX;
        }
        Ok(Net { steps, fixed, input, outputs, last })
    }

    pub fn run(&mut self, width: usize, pixels: &[f32]) -> Result<Vec<Array>> {
        let mut made: Vec<Option<Array>> = self.fixed.iter().map(|_| None).collect();
        made[self.input] = Some(Array { shape: vec![1, 1, HEIGHT, width], data: pixels.to_vec() });
        let mut room = Vec::new();
        for (i, (step, out)) in self.steps.iter().enumerate() {
            let get = |v: usize| made[v].as_ref().context("A value went missing");
            let done = match *step {
                Step::Conv { x, filters, bias, stride, pads } => {
                    let filters = self.fixed[filters].as_ref().context("Conv without filters")?;
                    let bias = bias.and_then(|b| self.fixed[b].as_ref());
                    conv(get(x)?, filters, bias, stride, pads, &mut room)?
                }
                Step::Add(a, b) => {
                    let (a, b) = (get(a)?, get(b)?);
                    ensure!(a.shape == b.shape, "Add of two sizes");
                    Array { shape: a.shape.clone(), data: a.data.iter().zip(&b.data).map(|(a, b)| a + b).collect() }
                }
                Step::Relu(x) => {
                    // (In place, when nothing else reads it.)
                    let mut a = if self.last[x] == i { made[x].take() } else { made[x].clone() }
                        .context("A value went missing")?;
                    a.data.iter_mut().for_each(|v| *v = v.max(0.0));
                    a
                }
            };
            for v in step.reads() {
                if self.last[v] == i {
                    made[v] = None;
                }
            }
            made[*out] = Some(done);
        }
        self.outputs
            .iter()
            .map(|&o| made[o].take().or_else(|| self.fixed[o].clone()).context("A result is missing"))
            .collect()
    }
}

impl Step {
    fn reads(&self) -> [usize; 2] {
        match *self {
            Step::Conv { x, .. } | Step::Relu(x) => [x, x],
            Step::Add(a, b) => [a, b],
        }
    }
}

/// How a convolution moves over the picture, and the room round it.
fn conv_settings(node: &[(u64, Field)], kernel: &[usize]) -> Result<([usize; 2], [usize; 4])> {
    let (mut stride, mut pads) = ([1, 1], [0; 4]);
    for a in parts(node, 5) {
        let a = fields(a)?;
        let mut v = ints(&a, 8)?;
        if v.is_empty() {
            v = ints(&a, 3)?;
        }
        let v: Vec<usize> = v.into_iter().map(|v| v.clamp(0, 64) as usize).collect();
        match text(&a, 1)?.as_str() {
            "strides" if v.len() == 2 && !v.contains(&0) => stride.copy_from_slice(&v),
            "pads" if v.len() == 4 => pads.copy_from_slice(&v),
            "kernel_shape" if v == kernel => {}
            "dilations" if v == [1, 1] => {}
            "group" if v == [1] => {}
            other => bail!("Conv with this {other} isn't supported"),
        }
    }
    Ok((stride, pads))
}

/// Two of the file's arrays multiplied or added, the second maybe with one
/// number a filter.
fn joined(a: &Array, b: &Array, times: bool) -> Result<Array> {
    let (big, small) = if a.data.len() >= b.data.len() { (a, b) } else { (b, a) };
    let one_each = small.shape.len() == big.shape.len()
        && small.shape.first() == big.shape.first()
        && small.shape.iter().skip(1).all(|&n| n == 1);
    ensure!(!small.data.is_empty() && (big.shape == small.shape || one_each), "Sizes that don't go together");
    let each = big.data.len() / small.data.len();
    let with = |(i, x): (usize, &f32)| {
        let y = small.data[i / each];
        if times { x * y } else { x + y }
    };
    Ok(Array { shape: big.shape.clone(), data: big.data.iter().enumerate().map(with).collect() })
}

/// Every filter on every place of the picture `x` it fits. The places are
/// laid out as columns in `room`, so it's all one matrix product.
fn conv(
    x: &Array,
    filters: &Array,
    bias: Option<&Array>,
    stride: [usize; 2],
    pads: [usize; 4],
    room: &mut Vec<f32>,
) -> Result<Array> {
    let ([1, deep, h, w], [count, deep_too, kh, kw]) = (&x.shape[..], &filters.shape[..]) else {
        bail!("Conv of an odd size");
    };
    let (deep, h, w, count, kh, kw) = (*deep, *h, *w, *count, *kh, *kw);
    let (tall, wide) = (h + pads[0] + pads[2], w + pads[1] + pads[3]);
    ensure!(deep == *deep_too && kh > 0 && kw > 0 && tall >= kh && wide >= kw, "Conv sizes that don't go together");
    let (oh, ow) = ((tall - kh) / stride[0] + 1, (wide - kw) / stride[1] + 1);
    let (places, taps) = (oh * ow, deep * kh * kw);
    let plain = kh == 1 && kw == 1 && stride == [1, 1] && pads == [0; 4];
    if !plain {
        room.clear();
        room.resize(taps * places, 0.0);
        for (tap, line) in room.chunks_exact_mut(places).enumerate() {
            let (c, ky, kx) = (tap / (kh * kw), tap / kw % kh, tap % kw);
            // (The places where this part of the filter is on the picture.)
            let from = pads[1].saturating_sub(kx).div_ceil(stride[1]);
            let to = (w + pads[1]).saturating_sub(kx).div_ceil(stride[1]).min(ow);
            for (oy, line) in line.chunks_exact_mut(ow).enumerate() {
                let y = oy * stride[0] + ky;
                if y < pads[0] || y - pads[0] >= h || from >= to {
                    continue;
                }
                let row = &x.data[(c * h + y - pads[0]) * w..][..w];
                let row = &row[from * stride[1] + kx - pads[1]..];
                if stride[1] == 1 {
                    line[from..to].copy_from_slice(&row[..to - from]);
                } else {
                    line[from..to].iter_mut().zip(row.iter().step_by(stride[1])).for_each(|(o, v)| *o = *v);
                }
            }
        }
    }
    let mut data = vec![0.0; count * places];
    if let Some(b) = bias {
        data.chunks_exact_mut(places).zip(&b.data).for_each(|(line, &v)| line.fill(v));
    }
    add_product([count, taps, places], &filters.data, if plain { &x.data } else { room }, &mut data);
    Ok(Array { shape: vec![1, count, oh, ow], data })
}

/// `y += a * x`, row by row: `a` is `m` by `k`, `x` is `k` by `n`.
fn add_product([m, k, n]: [usize; 3], a: &[f32], x: &[f32], y: &mut [f32]) {
    // (The older of Accelerate's two: the newer one needs macOS 13.3.)
    #[link(name = "Accelerate", kind = "framework")]
    unsafe extern "C" {
        #[rustfmt::skip]
        fn cblas_sgemm(
            order: i32, turn_a: i32, turn_x: i32, m: i32, n: i32, k: i32,
            alpha: f32, a: *const f32, a_row: i32, x: *const f32, x_row: i32,
            beta: f32, y: *mut f32, y_row: i32,
        );
    }
    const BY_ROW: i32 = 101;
    const AS_IS: i32 = 111;
    assert!(a.len() == m * k && x.len() == k * n && y.len() == m * n);
    let [m, k, n] = [m, k, n].map(|v| i32::try_from(v).expect("a small model"));
    // SAFETY: the three have the sizes given, as just checked.
    unsafe {
        cblas_sgemm(BY_ROW, AS_IS, AS_IS, m, n, k, 1.0, a.as_ptr(), k, x.as_ptr(), n, 1.0, y.as_mut_ptr(), n);
    }
}

/// What a field of the file holds. (ONNX files are protocol buffers.)
enum Field<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

fn fields(mut b: &[u8]) -> Result<Vec<(u64, Field<'_>)>> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let key = varint(&mut b)?;
        let field = match key & 7 {
            0 => Field::Int(varint(&mut b)?),
            1 => Field::Bytes(cut(&mut b, 8)?),
            2 => {
                let n = varint(&mut b)?;
                Field::Bytes(cut(&mut b, usize::try_from(n)?)?)
            }
            5 => Field::Bytes(cut(&mut b, 4)?),
            _ => bail!("Not a model file"),
        };
        out.push((key >> 3, field));
    }
    Ok(out)
}

fn cut<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (a, rest) = b.split_at_checked(n).context("The model file is cut short")?;
    *b = rest;
    Ok(a)
}

fn varint(b: &mut &[u8]) -> Result<u64> {
    let mut v = 0;
    for i in 0..10 {
        let c = cut(b, 1)?[0];
        v |= u64::from(c & 127) << (7 * i);
        if c & 128 == 0 {
            return Ok(v);
        }
    }
    bail!("Not a model file")
}

/// The messages in field `number`.
fn parts<'a>(list: &[(u64, Field<'a>)], number: u64) -> Vec<&'a [u8]> {
    list.iter().filter_map(|(k, f)| if let Field::Bytes(b) = f { (*k == number).then_some(*b) } else { None }).collect()
}

fn texts(list: &[(u64, Field)], number: u64) -> Result<Vec<String>> {
    parts(list, number).into_iter().map(|b| Ok(String::from_utf8(b.to_vec())?)).collect()
}

/// The one there should be.
fn text(list: &[(u64, Field)], number: u64) -> Result<String> {
    let mut all = texts(list, number)?;
    ensure!(all.len() == 1, "Not a model ZigZag can run");
    Ok(all.remove(0))
}

/// Whole numbers, packed together or not.
fn ints(list: &[(u64, Field)], number: u64) -> Result<Vec<i64>> {
    let mut out = Vec::new();
    for (_, f) in list.iter().filter(|(k, _)| *k == number) {
        match f {
            Field::Int(v) => out.push(*v as i64),
            Field::Bytes(b) => {
                let mut b = *b;
                while !b.is_empty() {
                    out.push(varint(&mut b)? as i64);
                }
            }
        }
    }
    Ok(out)
}

/// One of the file's arrays, by name.
fn tensor(b: &[u8]) -> Result<(String, Array)> {
    let f = fields(b)?;
    let name = text(&f, 8)?;
    let shape = ints(&f, 1)?.into_iter().map(|v| Ok(usize::try_from(v)?)).collect::<Result<Vec<usize>>>()?;
    let raw = *parts(&f, 9).last().with_context(|| format!("{name} has no numbers"))?;
    let data: Vec<f32> = match ints(&f, 2)?.last() {
        Some(1) => raw.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect(),
        Some(2) => raw.iter().map(|&v| f32::from(v)).collect(),
        Some(3) => raw.iter().map(|&v| f32::from(v as i8)).collect(),
        Some(10) => raw.chunks_exact(2).map(|c| half(u16::from_le_bytes([c[0], c[1]]))).collect(),
        _ => return Err(anyhow!("{name} has numbers of a kind that isn't supported")),
    };
    let size = shape.iter().try_fold(1usize, |a, &b| a.checked_mul(b));
    ensure!(size == Some(data.len()), "{name} isn't the size it says");
    Ok((name, Array { shape, data }))
}

/// A number kept in 16 bits.
fn half(h: u16) -> f32 {
    let h = u32::from(h);
    let (sign, e, m) = (h >> 15 << 31, h >> 10 & 31, h & 1023);
    let size = match e {
        0 => m as f32 * 2f32.powi(-24),
        31 => f32::from_bits(255 << 23 | m << 13),
        _ => f32::from_bits((e + 112) << 23 | m << 13),
    };
    f32::from_bits(size.to_bits() | sign)
}
