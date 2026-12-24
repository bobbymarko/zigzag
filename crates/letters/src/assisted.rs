//! Optional second reads. The only input to the model is the raster from the original library.
//! No filename, authoring metadata, dictionaries or font data are available here.
use crate::Engine;
use serde_json::{json, Value};
pub type Needle = (i32, i32, u8);
type Range = std::ops::Range<usize>;
fn extent(p: &[Needle]) -> [f64; 4] {
    let (mut a, mut b, mut c, mut d) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for &(x, y, _) in p {
        a = a.min(x);
        b = b.min(y);
        c = c.max(x);
        d = d.max(y);
    }
    [a as f64, b as f64, (c - a) as f64, (d - b) as f64]
}
fn segments(p: &[Needle]) -> Vec<Range> {
    let mut out = Vec::new();
    let mut l = 0;
    for (i, &(_, _, flags)) in p.iter().enumerate().skip(1) {
        if flags != 0 {
            out.push(l..i);
            l = i
        }
    }
    out.push(l..p.len());
    out
}
fn is_ring(p: &[Needle]) -> bool {
    if p.len() < 24 {
        return false;
    }
    let [x, y, w, h] = extent(p);
    let radii: Vec<_> = p
        .iter()
        .map(|&(a, b, _)| (a as f64 - x - w / 2.).hypot(b as f64 - y - h / 2.))
        .collect();
    let n = p.len() as f64;
    let mean = radii.iter().sum::<f64>() / n;
    let sd = (radii.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / n).sqrt();
    let last = p[p.len() - 1];
    mean > 30.
        && sd < 0.03 * mean
        && w.min(h) > mean * 1.85
        && ((last.0 - p[0].0) as f64).hypot((last.1 - p[0].1) as f64) < 25.0_f64.max(0.2 * mean)
}
fn stroke(out: &mut Vec<Needle>, a: [f64; 2], b: [f64; 2], width: f64, offset: i32) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let d = dx.hypot(dy);
    let n = (d / 2.3).round_ties_even() as i32 + 1;
    for i in 0..=n {
        let t = i as f64 / n as f64;
        let z = (2 * (i % 2) - 1) as f64 * width / (2. * d);
        out.push((
            (a[0] + t * dx - dy * z).round_ties_even() as i32 + offset,
            (a[1] + t * dy + dx * z).round_ties_even() as i32,
            u8::from(i == 0),
        ));
    }
}
fn anchor(out: &mut Vec<Needle>, c: char, shift: i32) {
    let mut s = |a, b| stroke(out, a, b, 24., shift);
    if c == 'T' {
        s([0., 12.], [104., 12.]);
        s([52., 12.], [52., 160.]);
        return;
    }
    s([12., 0.], [12., 160.]);
    if c == 'H' {
        s([12., 80.], [92., 80.]);
    } else {
        s([12., 0.], [92., 160.]);
    }
    s([92., 0.], [92., 160.]);
}
fn frame(p: &[Needle], l: char, r: char) -> Vec<Needle> {
    let [x, y, _, h] = extent(p);
    let mut out = Vec::new();
    anchor(&mut out, l, 0);
    let mut right = 0;
    for (i, &(a, b, f)) in p.iter().enumerate() {
        let u = 134 + ((a as f64 - x) * (160. / h)).round_ties_even() as i32;
        let v = ((b as f64 - y) * (160. / h)).round_ties_even() as i32;
        right = right.max(u);
        out.push((u, v, if i == 0 { 1 } else { f }));
    }
    anchor(&mut out, r, right + 30);
    out
}
fn char_vote(v: &Value, l: char, r: char) -> Option<Value> {
    let lines = v["lines"].as_array()?;
    if lines.len() != 1 {
        return None;
    }
    let word: Vec<_> = lines[0]["text"].as_str()?.chars().collect();
    if word.len() != 3 || word[0] != l || word[2] != r || !word[1].is_alphanumeric() {
        return None;
    }
    let letter = &lines[0]["letters"][1];
    (letter["confidence"].as_f64()? >= 0.90).then(|| letter.clone())
}
fn repeating(p: &[Needle], parts: &[Range]) -> bool {
    if !(3..=16).contains(&parts.len()) {
        return false;
    }
    let mut low = [f64::MAX; 3];
    let mut high = [0.0_f64; 3];
    let mut centers = Vec::new();
    for part in parts {
        let q = &p[part.clone()];
        let [x, _, w, h] = extent(q);
        if w < 12. || h < 12. || q.len() < 35 {
            return false;
        }
        for (k, v) in [w, h, q.len() as f64].into_iter().enumerate() {
            low[k] = low[k].min(v);
            high[k] = high[k].max(v);
        }
        centers.push(x + w / 2.);
    }
    if high[0] > 1.68 * low[0]
        || high[1] > 1.68 * low[1]
        || high[2] > 1.35 * low[2]
        || centers.windows(2).any(|q| q[1] - q[0] < 0.5 * low[0])
    {
        return false;
    }
    // Avoid extending the middle answer to a row of unrelated shapes.
    let shape = |part: &Range| {
        let q = &p[part.clone()];
        let [x, y, w, h] = extent(q);
        let mut distances = [0.0; 50];
        for i in 0..25 {
            let t = q[(q.len() - 1) * i / 24];
            distances[2 * i] = (t.0 as f64 - x) / w;
            distances[2 * i + 1] = (t.1 as f64 - y) / h;
        }
        distances
    };
    let reference = shape(&parts[parts.len() / 2]);
    parts.iter().all(|s| {
        shape(s)
            .iter()
            .zip(reference)
            .map(|(a, b)| (a - b).abs())
            .sum::<f64>()
            / 50.
            < 0.25
    })
}
fn assemble(p: &[Needle], spans: &[Range], a: &Value, b: &Value) -> Value {
    let mut letters = Vec::new();
    let mut bases = Vec::new();
    let mut heights = Vec::new();
    let mut text = String::new();
    for range in spans {
        let [x, y, w, h] = extent(&p[range.clone()]);
        heights.push(h / 10.);
        let base = [(x + w / 2.) / 10., (y + h) / 10.];
        bases.push(base);
        let mut v = a.clone();
        v["baseline_mm"] = json!(base);
        v["confidence"] = json!(a["confidence"]
            .as_f64()
            .unwrap()
            .min(b["confidence"].as_f64().unwrap()));
        v["stitches"] = json!([[range.start, range.end]]);
        text.push_str(a["char"].as_str().unwrap());
        letters.push(v);
    }
    let single = letters.len() == 1;
    if single {
        let [x, y, w, h] = extent(p);
        bases = vec![[x / 10., (y + h) / 10.], [(x + w) / 10., (y + h) / 10.]];
    }
    heights.sort_by(f64::total_cmp);
    let height = heights[heights.len() / 2];
    let curve = bases
        .iter()
        .any(|b| (b[1] - bases[0][1]).abs() > height * 0.115);
    let alts:Vec<_>=a["top3"].as_array().unwrap().iter().map(|q|json!({"text":q["char"].as_str().unwrap().repeat(spans.len()),"log_score":q["confidence"].as_f64().unwrap_or(0.).max(1.0e-12).ln()})).collect();
    json!({"text":text,"quality":letters[0]["confidence"],"letters":letters,"top3":alts,"height_mm":height,"baseline":{"points_mm":bases,"kind":if curve{"curved"}else{"straight"}},"method":if single{"compact"}else{"repeating"},"review":true})
}
// A satin column repeatedly crosses its local centerline. A fill or
// running outline generally keeps travelling along a row instead.
fn satin_run(p: &[Needle]) -> bool {
    if !(36..=2600).contains(&p.len()) {
        return false;
    }
    let [_, _, w, h] = extent(p);
    if w.min(h) < 16. || w.max(h) > 695. {
        return false;
    }
    let turns = p
        .windows(3)
        .filter(|t| {
            let a = (t[1].0 - t[0].0) as f64;
            let b = (t[1].1 - t[0].1) as f64;
            let c = (t[2].0 - t[1].0) as f64;
            let d = (t[2].1 - t[1].1) as f64;
            let u = a.hypot(b);
            let v = c.hypot(d);
            u > 4. && v > 4. && a * c + b * d < -0.76 * u * v
        })
        .count();
    turns as f64 > 0.54 * p.len() as f64
}
fn disconnected(p: &[Needle], part: &Range) -> bool {
    let [x, y, w, h] = extent(&p[part.clone()]);
    let margin = 0.36 * h.max(w);
    p[..part.start]
        .iter()
        .chain(&p[part.end..])
        .all(|&(a, b, _)| {
            let u = a as f64;
            let v = b as f64;
            (u - u.clamp(x, x + w)).hypot(v - v.clamp(y, y + h)) > margin
        })
}
// Retry only when independently sewn columns plausibly form a row.
// The temporary row never supplies indices or coordinates to the caller.
fn row_read(
    engine: &mut Engine,
    p: &[Needle],
    parts: &[Range],
    base: &mut Value,
) -> Result<Option<Value>, String> {
    let n = parts.len();
    if !(3..=14).contains(&n) || !parts.iter().all(|r| satin_run(&p[r.clone()])) {
        return Ok(None);
    }
    let boxes: Vec<_> = parts.iter().map(|r| extent(&p[r.clone()])).collect();
    let center = |i: usize| {
        let [x, y, w, h] = boxes[i];
        (x + w * 0.5, y + h * 0.5)
    };
    let delta = |i: usize, j: usize| {
        let a = center(i);
        let b = center(j);
        (b.0 - a.0, b.1 - a.1)
    };
    let (dx, dy) = delta(0, n - 1);
    let stack = dy > 0. && dx.abs() < 0.27 * dy;
    let mut heights: Vec<_> = boxes.iter().map(|a| a[3]).collect();
    heights.sort_by(f64::total_cmp);
    let h = heights[n / 2];
    if h < 38. || heights[n - 1] > heights[0] * 2.2 {
        return Ok(None);
    }
    for i in 1..n {
        let (x, y) = delta(i - 1, i);
        if (if stack { y } else { x }) < 0.29 * h || x.hypot(y) > 2.05 * h {
            return Ok(None);
        }
    }
    let tangent = |i: usize| {
        let (x, y) = delta(i.saturating_sub(1), (i + 1).min(n - 1));
        y.atan2(x)
    };
    let arc = !stack && n >= 4 && (tangent(n - 1) - tangent(0)).abs() > 0.38;
    let varied = heights[n - 1] > 1.23 * heights[0];
    if !arc && !stack && !varied {
        return Ok(None);
    }
    let mut points = Vec::with_capacity(p.len());
    let mut bases = Vec::new();
    let mut caps = Vec::new();
    let mut x = 0.;
    for (i, r) in parts.iter().enumerate() {
        let (cx, cy) = center(i);
        let ang = if !arc {
            0.
        } else if i == 0 {
            1.5 * tangent(0) - 0.5 * tangent(1)
        } else if i + 1 == n {
            1.5 * tangent(i) - 0.5 * tangent(i - 1)
        } else {
            tangent(i)
        };
        let (s, c) = ang.sin_cos();
        let mut lo = f64::MAX;
        let mut hi = f64::MIN;
        let mut top = f64::MAX;
        let mut bottom = f64::MIN;
        let local = |a: i32, b: i32| {
            let (u, v) = (a as f64 - cx, b as f64 - cy);
            (c * u + s * v, c * v - s * u)
        };
        for &(a, b, _) in &p[r.clone()] {
            let (u, v) = local(a, b);
            lo = lo.min(u);
            hi = hi.max(u);
            top = top.min(v);
            bottom = bottom.max(v);
        }
        let height = bottom - top;
        let ratio = (hi - lo) / height;
        if !(0.14..=1.85).contains(&ratio) || !(34.0..=540.).contains(&height) {
            return Ok(None);
        }
        let width = if !stack && !arc {
            ratio.clamp(0.61, 0.79)
        } else {
            ratio
        } * 130.;
        for &(a, b, f) in &p[r.clone()] {
            let (u, v) = local(a, b);
            points.push((
                (x + (u - lo) * width / (hi - lo)).round() as i32,
                ((v - top) * 130. / height).round() as i32,
                f & 3,
            ));
        }
        x += width + 17.;
        bases.push([
            (cx + c * (lo + hi) * 0.5 - s * bottom) * 0.1,
            (cy + s * (lo + hi) * 0.5 + c * bottom) * 0.1,
        ]);
        caps.push(height / 10.);
    }
    let mut v = engine
        .raw_read_needles(&points)
        .map_err(|e| e.to_string())?;
    base["crops"] = json!(base["crops"].as_u64().unwrap_or(0) + v["crops"].as_u64().unwrap_or(0));
    if v["lines"].as_array().map(Vec::len) != Some(1) {
        return Ok(None);
    }
    let line = &mut v["lines"][0];
    if line["quality"].as_f64().unwrap_or(0.) < 0.92
        || ornament(line)
        || line["letters"].as_array().map(Vec::len) != Some(n)
        || !line["text"]
            .as_str()
            .unwrap_or("")
            .chars()
            .all(|u| u.is_alphanumeric())
    {
        return Ok(None);
    }
    for (i, ch) in line["letters"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        if ch["confidence"].as_f64().unwrap_or(0.) < 0.53 {
            return Ok(None);
        }
        let r = &parts[i];
        let Some(ranges) = ch["stitches"].as_array() else {
            return Ok(None);
        };
        let mut overlap = 0;
        for pair in ranges {
            let lo = pair[0].as_u64().unwrap_or(0) as usize;
            let hi = pair[1].as_u64().unwrap_or(0) as usize;
            overlap += hi.min(r.end).saturating_sub(lo.max(r.start));
        }
        if overlap * 2 <= r.len() {
            return Ok(None);
        }
        ch["baseline_mm"] = json!(bases[i]);
        ch["stitches"] = json!([[r.start, r.end]]);
    }
    caps.sort_by(f64::total_cmp);
    line["height_mm"] = json!(caps[n / 2]);
    line["baseline"] = json!({"kind":if arc{"curved"}else{"straight"},"points_mm":bases});
    line["method"] = json!(if stack {
        "stacked"
    } else if arc {
        "arc"
    } else {
        "variable_height"
    });
    line["review"] = json!(true);
    v["crops"] = base["crops"].clone();
    Ok(Some(v))
}
fn ornament(line: &Value) -> bool {
    let word = line["text"].as_str().unwrap_or("").to_lowercase();
    let letters: Vec<_> = word.chars().filter(|c| c.is_alphanumeric()).collect();
    let n = letters.len();
    if n < 2 {
        return false;
    }
    let mut hist = std::collections::BTreeMap::new();
    for c in &letters {
        *hist.entry(*c).or_insert(0usize) += 1;
    }
    if hist.len() == 1 && "o0v1ilxnumw4".contains(letters[0]) {
        return true;
    }
    // A low-diversity proposal with a weak letter often comes from a
    // border. Use local evidence without changing the line-quality cut.
    let low_diversity = (n >= 3 && hist.len() == 1) || (n >= 5 && hist.len() <= 2);
    low_diversity
        && line["letters"].as_array().is_some_and(|xs| {
            xs.iter()
                .any(|x| x["confidence"].as_f64().unwrap_or(0.) < 0.65)
        })
}
pub fn read(engine: &mut Engine, p: &[Needle]) -> Result<Value, String> {
    read_with_options(engine, p, false)
}
/// Only set allow_ambiguous after a user has selected the region as lettering.
pub fn read_with_options(
    engine: &mut Engine,
    p: &[Needle],
    allow_ambiguous: bool,
) -> Result<Value, String> {
    let mut result = read_candidate(engine, p, allow_ambiguous)?;
    let optional = result
        .as_object_mut()
        .and_then(|v| v.remove("pending_line"));
    if result["status"] == "not text" && result["needles"].as_u64() == Some(p.len() as u64) {
        if let Some(line) = optional.filter(|v| !v.is_null() && !ornament(v)) {
            result["lines"] = json!([line]);
            result["status"] = json!("text");
        }
    }
    if !allow_ambiguous && result["status"] == "text" {
        let lines = result["lines"].as_array_mut().unwrap();
        lines.retain(|v| !artwork(v) && !inconsistent_repeat(v, p).unwrap_or(false));
        if lines.is_empty() {
            result["status"] = json!("not text");
        }
    }
    if let Some(lines) = result["lines"].as_array_mut() {
        let single = lines.len() == 1;
        lines.retain_mut(|line| {
            let scores = line.as_object_mut().and_then(|m| m.remove("row_evidence"));
            allow_ambiguous
                || !single
                || !scores.is_some_and(|s| decorative_row(line, &s, p) == Some(true))
        });
        if single && lines.is_empty() {
            result["status"] = json!("not text");
        }
    }
    // A word and number may touch even though the author intended a
    // separator. Supply the competing spacing to the sew-back check only
    // after all optical voting and artwork rejection have finished.
    if let Some(lines) = result["lines"].as_array_mut() {
        for line in lines {
            small_capitals(line, p);
            number_alternative(line);
            initial_choice(line, p);
            let _ = optical_initial(line);
            let gap = line
                .as_object_mut()
                .and_then(|v| v.remove("gap_score"))
                .and_then(|x| x.as_f64());
            let _ = numeric_gap(line, p, gap);
        }
    }
    if !allow_ambiguous && result["status"] == "text" {
        if let Some([line]) = result["lines"].as_array().map(Vec::as_slice) {
            if reversed_icons(line, p) == Some(true) {
                result["status"] = json!("not text");
                result["lines"] = json!([]);
            }
        }
    }
    if let Some(lines) = result["lines"].as_array_mut() {
        for line in lines {
            if let Some(pair) = line.as_object_mut().and_then(|m| m.remove("stem_proposal")) {
                if line["text"] != pair[0] || line["top3"][0]["reason"].is_string() {
                    continue;
                }
                let Some(new) = pair[1].as_str() else {
                    continue;
                };
                let Some(ch) = new.get(..1) else {
                    continue;
                };
                let Some(conf) = line["letters"][0]["top3"]
                    .as_array()
                    .and_then(|v| v.iter().find(|x| x["char"] == ch))
                    .and_then(|x| x["confidence"].as_f64())
                else {
                    continue;
                };
                if promote(line, new, "stem_rank") {
                    line["letters"][0]["char"] = json!(ch);
                    line["letters"][0]["confidence"] = json!(conf);
                }
            }
        }
    }
    if let Some(lines) = result["lines"].as_array_mut() {
        if lines.len() == 1 {
            let _ = relative_spacing(&mut lines[0], p);
        }
    }
    Ok(result)
}

// A title set in small capitals can look like an uppercase word.
// Require evidence from the learned case map and the measured heights.
fn small_capitals(line: &mut Value, p: &[Needle]) {
    let case = line
        .as_object_mut()
        .and_then(|m| m.remove("case_signal"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.);
    if case < 0.4
        || line["top3"][0]["reason"].is_string()
        || line["art_fraction"].as_f64().unwrap_or(1.) >= 0.80
    {
        return;
    }
    let Some(word) = line["text"].as_str() else {
        return;
    };
    if !(4..=18).contains(&word.len())
        || !word.bytes().all(|c| c.is_ascii_alphabetic())
        || !word.as_bytes()[0].is_ascii_uppercase()
        || word.bytes().skip(1).filter(u8::is_ascii_uppercase).count() * 2 < word.len() - 1
    {
        return;
    }
    let Some(letters) = line["letters"].as_array() else {
        return;
    };
    if letters.len() != word.len() {
        return;
    }
    let mut heights = Vec::new();
    let mut bottoms = Vec::new();
    for letter in letters {
        let Some(spans) = letter["stitches"].as_array() else {
            return;
        };
        let mut ys = Vec::new();
        for span in spans {
            let (Some(a), Some(b)) = (span[0].as_u64(), span[1].as_u64()) else {
                return;
            };
            let Some(part) = p.get(a as usize..b as usize) else {
                return;
            };
            ys.extend(part.iter().map(|pt| pt.1 as f64));
        }
        if ys.len() < 6 {
            return;
        }
        ys.sort_unstable_by(f64::total_cmp);
        let tail = ys.len() / 100;
        let bottom = ys[ys.len() - 1 - tail];
        heights.push(bottom - ys[tail]);
        bottoms.push(bottom);
    }
    let cap = heights[0];
    let med = |mut v: Vec<f64>| {
        v.sort_unstable_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let body = med(heights[1..].to_vec());
    let baseline = med(bottoms[1..].to_vec());
    // In an upright small-cap word the first letter rises above
    // every later letter. A median alone can mistake brush variation
    // and prominent descenders for a change of case.
    let first_top = bottoms[0] - cap;
    if cap < 45.
        || heights
            .iter()
            .zip(&bottoms)
            .skip(1)
            .any(|(h, b)| b - h < first_top + 0.10 * cap)
        || !(0.55..0.93).contains(&(body / cap))
        || (bottoms[0] - baseline).abs() > 0.115 * cap
        || heights[1..]
            .iter()
            .filter(|&&h| h > 0.97 * cap || (h - body).abs() > 0.15 * cap)
            .count()
            * 3
            > heights.len() - 1
    {
        return;
    }
    let mut text = word.to_owned();
    text[1..].make_ascii_lowercase();
    let Some(old) = line["top3"].as_array() else {
        return;
    };
    if old.iter().any(|v| {
        v["text"]
            .as_str()
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_whitespace())
            .count()
            <= 3
    }) {
        return;
    }
    let mut choices = vec![json!({"text":text,"reason":"small_capitals","log_score":null})];
    choices.extend(old.iter().filter(|v| v["text"] != text).take(2).cloned());
    for (letter, ch) in line["letters"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(text.chars())
        .skip(1)
    {
        if letter["char"] == ch.to_string() {
            continue;
        }
        let prior = letter["confidence"].as_f64().unwrap_or(0.).clamp(0., 1.);
        let confidence = prior / (1. + (-case).exp());
        let mut alternatives = vec![json!({"char":ch,"confidence":confidence})];
        if let Some(xs) = letter["top3"].as_array() {
            for v in xs.iter().filter(|v| v["char"] != ch.to_string()).take(2) {
                let other = v["confidence"].as_f64().unwrap_or(0.);
                let value = if v["char"] == letter["char"] {
                    (other - confidence).max(0.)
                } else {
                    other
                };
                alternatives.push(json!({"char":v["char"],"confidence":value}));
            }
        }
        alternatives.sort_by(|a, b| {
            b["confidence"]
                .as_f64()
                .unwrap()
                .total_cmp(&a["confidence"].as_f64().unwrap())
        });
        letter["char"] = json!(ch);
        letter["confidence"] = json!(confidence);
        letter["top3"] = json!(alternatives);
    }
    line["text"] = json!(text);
    line["top3"] = json!(choices);
    line["review"] = json!(true);
}
fn number_alternative(line: &mut Value) {
    let Some(text) = line["text"].as_str() else {
        return;
    };
    let count = text
        .bytes()
        .rev()
        .take_while(|ch| ch.is_ascii_digit())
        .count();
    if !(2..=4).contains(&count) {
        return;
    }
    let (prefix, digits) = text.split_at(text.len() - count);
    let stem = prefix.trim_end();
    let Some((prev, part)) = stem.rsplit_once(' ') else {
        return;
    };
    if prev.chars().count() < 2
        || !(2..=5).contains(&part.chars().count())
        || !part.chars().all(char::is_alphabetic)
        || !prev.chars().last().is_some_and(char::is_alphabetic)
    {
        return;
    }
    let sep = if stem == prefix { " " } else { "" };
    let other = format!("{stem}{sep}{digits}");
    let Some(items) = line["top3"].as_array_mut() else {
        return;
    };
    if items.iter().any(|x| x["text"] == other) {
        return;
    }
    // Keep the best two readings, including the original if geometry
    // changed the winner. Keep a close third optical reading as well.
    if items.len() >= 3
        && items[0]["log_score"]
            .as_f64()
            .zip(items[2]["log_score"].as_f64())
            .is_some_and(|(best, third)| best - third < 2.5)
    {
        return;
    }
    items.truncate(2);
    items.push(json!({"text":other,"log_score":null,"reason":"number_spacing"}));
}
// Repetition and concentric borders can look like a row of initials.
// Require support from most of the inked width, so one unusual capital
// cannot veto a whole line. These scores are not probabilities.
fn artwork(v: &Value) -> bool {
    let number = |key: &str| v[key].as_f64().unwrap_or(0.);
    // The learned lettering score is an independent check on very
    // strong artwork evidence. Digits can look like decorative loops.
    if number("lettering") < -3.60 && number("art_fraction") >= 0.86 && number("art_score") >= 1.0 {
        let word = v["text"].as_str().unwrap_or("");
        if word.chars().count() >= 2 && word.chars().all(|ch| ch.is_alphabetic()) {
            return true;
        }
    }
    // A weak reading of the same alphabetic symbol four or more
    // times can be a border. Keep numbers and short initials untouched.
    if number("legibility") < -1.2
        && number("quality") < 0.94
        && number("art_fraction") >= 0.90
        && number("art_score") > 1.1
    {
        let w = v["text"].as_str().unwrap_or("").to_lowercase();
        if let Some(ch) = w.chars().next() {
            if ch.is_alphabetic() && w.chars().count() >= 4 && w.chars().all(|t| t == ch) {
                return true;
            }
        }
    }
    // Keep the original rejection rule intact. The new score may only
    // suppress another proposal. A manual selection can still opt out.
    reject_art(
        v,
        number("prior_art_score"),
        number("prior_art_fraction"),
        0.90,
    ) || reject_art(v, number("art_score"), number("art_fraction"), 0.85)
}
fn reject_art(v: &Value, score: f64, fraction: f64, repeat_min: f64) -> bool {
    if score < 1.8 || fraction < 0.80 || v["quality"].as_f64().unwrap_or(0.) >= 0.98 {
        return false;
    }
    if score >= 3.5 {
        return true;
    }
    let mut chars = v["text"]
        .as_str()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_whitespace());
    let first = chars.next();
    let repeated = chars.clone().count() >= 1 && chars.all(|c| Some(c) == first);
    (fraction >= repeat_min && repeated) || (fraction >= 0.90 && v["method"] == "outside_ring")
}
fn read_candidate(
    engine: &mut Engine,
    p: &[Needle],
    allow_ambiguous: bool,
) -> Result<Value, String> {
    let mut base = engine.raw_read_needles(p).map_err(|e| e.to_string())?;
    // Repeated chevrons, bars, rings and lightning shapes make persuasive
    // glyphs. A user who has already selected lettering can opt in to these.
    if !allow_ambiguous && base["status"] == "text" {
        let original = base["lines"][0]["text"].clone();
        let lines = base["lines"].as_array_mut().unwrap();
        lines.retain(|line| !ornament(line));
        if lines.is_empty() {
            base["status"] = json!("not text");
            if !p.iter().skip(1).any(|t| t.2 & 4 != 0) {
                if let Some(alt) = row_read(engine, p, &segments(p), &mut base)? {
                    if alt["lines"][0]["text"] == original {
                        return Ok(alt);
                    }
                }
            }
            return Ok(base);
        }
    }
    if p.len() < 35 || base["status"] == "unsupported" {
        return Ok(base);
    }
    let parts = segments(p);
    if parts.len() >= 3 && is_ring(&p[parts[0].clone()]) {
        let skip = parts[0].end;
        let mut alt = engine
            .raw_read_needles(&p[skip..])
            .map_err(|e| e.to_string())?;
        let views = base["crops"].as_u64().unwrap_or(0) + alt["crops"].as_u64().unwrap_or(0);
        base["crops"] = json!(views);
        if alt["lines"].as_array().map(Vec::len) == Some(1)
            && (allow_ambiguous || !ornament(&alt["lines"][0]))
            && alt["lines"][0]["quality"].as_f64().unwrap_or(0.) >= 0.94
        {
            for c in alt["lines"][0]["letters"].as_array_mut().unwrap() {
                for pair in c["stitches"].as_array_mut().unwrap() {
                    for n in pair.as_array_mut().unwrap() {
                        *n = json!(n.as_u64().unwrap() + skip as u64);
                    }
                }
            }
            alt["lines"][0]["method"] = json!("outside_ring");
            alt["lines"][0]["review"] = json!(true);
            alt["crops"] = json!(views);
            alt["needles"] = json!(p.len());
            return Ok(alt);
        }
        return Ok(base);
    }
    if base["status"] == "text" {
        if base["lines"].as_array().map(Vec::len) == Some(1)
            && (3..=14).contains(&parts.len())
            && !p.iter().skip(1).any(|q| q.2 & 4 != 0)
        {
            let raw = base["lines"][0]["text"].as_str().unwrap_or("").to_string();
            let spaces = raw.chars().filter(|c| c.is_whitespace()).count();
            let mixed = raw.chars().any(|c| c.is_lowercase())
                && raw.chars().skip(1).any(|c| c.is_uppercase());
            if spaces >= 2 || mixed {
                if let Some(row) = row_read(engine, p, &parts, &mut base)? {
                    let alt = &row["lines"][0];
                    let word = alt["text"].as_str().unwrap_or("");
                    let clean = word.chars().all(|c| c.is_uppercase() || c.is_ascii_digit());
                    let rising = parts.windows(2).all(|pair| {
                        extent(&p[pair[1].clone()])[3] > 1.055 * extent(&p[pair[0].clone()])[3]
                    });
                    if clean
                        && ((mixed && alt["method"] == "variable_height" && rising)
                            || (alt["method"] == "arc"
                                && spaces >= 2
                                && raw.split_whitespace().count() * 2 >= parts.len()))
                    {
                        return Ok(row);
                    }
                }
            }
        }
        return Ok(base);
    }
    if p.iter().skip(1).any(|q| q.2 & 4 != 0) {
        if (2..=6).contains(&parts.len()) {
            let islands: Vec<_> = parts
                .iter()
                .filter(|r| satin_run(&p[(**r).clone()]) && disconnected(p, r))
                .collect();
            if islands.len() == 1 {
                let r = islands[0];
                let q = read_with_options(engine, &p[r.clone()], allow_ambiguous)?;
                base["crops"] =
                    json!(base["crops"].as_u64().unwrap_or(0) + q["crops"].as_u64().unwrap_or(0));
                if q["lines"][0]["method"] == "compact"
                    && q["lines"][0]["quality"].as_f64().unwrap_or(0.) >= 0.92
                {
                    let mut line = q["lines"][0].clone();
                    line["letters"][0]["stitches"] = json!([[r.start, r.end]]);
                    line["method"] = json!("isolated");
                    base["lines"] = json!([line]);
                    base["status"] = json!("text");
                }
            }
        }
        return Ok(base);
    }
    if let Some(row) = row_read(engine, p, &parts, &mut base)? {
        return Ok(row);
    }
    let [_, _, w, h] = extent(p);
    let spans = if repeating(p, &parts) {
        parts
    } else if (42.0..=515.).contains(&h)
        && w > h * 0.12
        && w < h * 1.35
        && parts.len() <= 6
        && p.len() <= 2600
    {
        vec![0..p.len()]
    } else {
        return Ok(base);
    };
    let sample = &p[spans[spans.len() / 2].clone()];
    let mut votes = Vec::new();
    let mut strong_initial = spans.len() == 1 && base["pending_line"].is_null();
    for (l, r) in [('H', 'T'), ('N', 'H')] {
        let v = engine
            .raw_read_needles(&frame(sample, l, r))
            .map_err(|e| e.to_string())?;
        base["crops"] =
            json!(base["crops"].as_u64().unwrap_or(0) + v["crops"].as_u64().unwrap_or(0));
        let Some(vote) = char_vote(&v, l, r) else {
            if votes.is_empty()
                && spans.len() == 1
                && base["status"] == "not text"
                && base["pending_line"].is_null()
            {
                if let Some(line) = retry_initial(engine, p, &v, &mut base)? {
                    base["lines"] = json!([line]);
                    base["status"] = json!("text");
                }
            }

            return Ok(base);
        };
        let observed = &v["lines"][0];
        strong_initial &= vote["confidence"].as_f64().unwrap_or(0.) >= 0.97
            && observed["quality"].as_f64().unwrap_or(0.) >= 0.90
            && observed["lettering"].as_f64().unwrap_or(0.) >= 0.6
            && observed["legibility"].as_f64().unwrap_or(0.) >= 0.3
            && observed["art_score"].as_f64().unwrap_or(10.) < 0.65;
        votes.push(vote);
    }
    // A circle, chevron, single bar or simple cross can be literal artwork.
    // The two surrounding letters provide no evidence of intent.
    let ambiguous = matches!(
        votes[0]["char"].as_str(),
        Some(
            "M" | "W" | "m" | "w" | "4" | "0" | "O" | "o" | "v" | "V" | "I" | "l" | "1" | "X" | "x"
        )
    );
    // A pair of synthetic neighbors already agrees on this glyph.
    // Hooks, posts and forks also need strong evidence within the glyph.
    let weak_shape = matches!(votes[0]["char"].as_str(), Some("T" | "Y" | "J" | "C"))
        && votes
            .iter()
            .any(|q| q["confidence"].as_f64().unwrap_or(0.) < 0.98);
    let confirmed =
        weak_shape && strong_initial && initial_profile(p, votes[0]["char"].as_str().unwrap_or(""));
    if (ambiguous || (weak_shape && !confirmed)) && !allow_ambiguous {
        return Ok(base);
    }
    if votes[0]["char"] == votes[1]["char"] {
        base["lines"] = json!([assemble(p, &spans, &votes[0], &votes[1])]);
        base["status"] = json!("text");
        base["lines"][0]["ambiguous"] = json!(ambiguous);
    }
    Ok(base)
}

// Identical letters usually retain their width within a straight word.
// Ignore touching, angled, small or explicitly reconstructed characters.
// Repeated letters typically agree in size. Exempt angled, curved,
// touching, very small and explicitly reconstructed lettering.
fn inconsistent_repeat(v: &Value, p: &[Needle]) -> Option<bool> {
    let text = v["text"].as_str()?;
    let first = text.chars().next()?;
    if !first.is_alphanumeric()
        || !text.chars().skip(1).all(|c| c == first)
        || !v["method"].is_null()
        || v["baseline"]["kind"] != "straight"
    {
        return None;
    }
    let chars = v["letters"].as_array()?;
    if chars.len() < 2 {
        return None;
    }
    let line = v["baseline"]["points_mm"].as_array()?;
    let (a, b) = (line.first()?, line.last()?);
    let dx = (b[0].as_f64()? - a[0].as_f64()?).abs();
    let dy = (b[1].as_f64()? - a[1].as_f64()?).abs();
    let fraction = v["art_fraction"].as_f64()?;
    if dy > 0.35 * dx || v["art_score"].as_f64()? < 0.5 || fraction < 0.70 {
        return None;
    }
    let (mut prev, mut min_w, mut max_w, mut min_h, mut max_h) =
        (i32::MIN, i32::MAX, 0, i32::MAX, 0);
    let (mut min_y, mut max_y, mut min_end, mut max_end) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    let (mut min_count, mut max_count) = (usize::MAX, 0);
    let mut gap = i32::MAX;
    // Some repeated emblems resemble A, but their crossbar extends
    // beyond both feet. Require this profile on every component.
    let mut extended_bar = first == 'A' && v["lettering"].as_f64().is_some_and(|n| n < 0.);
    let mut separate = true;
    for ch in chars {
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        let mut count = 0;
        for run in ch["stitches"].as_array()? {
            let (start, end) = (run[0].as_u64()? as usize, run[1].as_u64()? as usize);
            let pts = p.get(start..end)?;
            separate &=
                (start == 0 || p.get(start)?.2 != 0) && (end == p.len() || p.get(end)?.2 != 0);
            count += pts.len();
            for &(x, y, _) in pts {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
        if count < 12 || x1 - x0 < 15 || y1 - y0 < 30 || x0 < prev + 2 {
            return None;
        }
        if extended_bar {
            let (mut left, mut right, mut low, mut high) = (x1, x0, x1, x0);
            for run in ch["stitches"].as_array()? {
                for &(x, y, _) in p.get(run[0].as_u64()? as usize..run[1].as_u64()? as usize)? {
                    let h = (y - y0) as f64 / (y1 - y0) as f64;
                    if h > 0.25 && h < 0.70 {
                        left = left.min(x);
                        right = right.max(x);
                    } else if h > 0.80 {
                        low = low.min(x);
                        high = high.max(x);
                    }
                }
            }
            let width = (x1 - x0) as f64;
            extended_bar =
                (right - left) as f64 > 0.95 * width && ((high - low) as f64) < 0.90 * width;
        }
        if prev != i32::MIN {
            gap = gap.min(x0 - prev);
        }
        prev = x1;
        min_w = min_w.min(x1 - x0);
        max_w = max_w.max(x1 - x0);
        min_h = min_h.min(y1 - y0);
        max_h = max_h.max(y1 - y0);
        min_y = min_y.min(y0);
        max_y = max_y.max(y0);
        min_end = min_end.min(y1);
        max_end = max_end.max(y1);
        min_count = min_count.min(count);
        max_count = max_count.max(count);
    }
    if extended_bar
        && separate
        && dy <= 0.17 * dx
        && min_count >= 15
        && max_h >= 40
        && gap as f64 >= 0.04 * max_h as f64
    {
        return Some(true);
    }
    if fraction >= 0.80
        && (max_w as f64 > 1.25 * min_w as f64 || max_h as f64 > 1.10 * min_h as f64)
    {
        return Some(true);
    }
    // Smaller changes in size are inconclusive on their own. Require
    // independently sewn glyphs, uneven edges and another disagreement.
    let drift = (max_y - min_y).max(max_end - min_end);
    Some(
        separate
            && dy <= 0.17 * dx
            && min_count >= 15
            && max_h >= 40
            && gap as f64 > 0.04 * max_h as f64
            && drift as f64 > 0.06 * max_h as f64
            && max_h as f64 > 1.04 * min_h as f64
            && (max_w as f64 > 1.12 * min_w as f64 || max_count as f64 > 1.12 * min_count as f64),
    )
}

// An upside-down H-T frame can look like L-H-H. Require aligned,
// equally broad terminals and a single crossbar before retrying that
// interpretation. Rails and ladders can otherwise pass both readings.
fn upright_h(p: &[Needle]) -> bool {
    let [x0, y0, w, h] = extent(p);
    let mut left = [1f64; 4];
    let mut right = [0f64; 4];
    let (mut top, mut bottom) = (1f64, 0f64);
    for &(x, y, _) in p {
        let x = (x as f64 - x0) / w;
        let y = (y as f64 - y0) / h;
        if x > 0.37 && x < 0.63 {
            top = top.min(y);
            bottom = bottom.max(y);
        }
        if (y <= 0.03 || y >= 0.97) && (x < 0.45 || x > 0.55) {
            let i = 2 * usize::from(y >= 0.97) + usize::from(x > 0.55);
            left[i] = left[i].min(x);
            right[i] = right[i].max(x);
        }
    }
    let (mut lo, mut hi) = (1f64, 0f64);
    for i in 0..4 {
        let d = right[i] - left[i];
        lo = lo.min(d);
        hi = hi.max(d);
    }
    // Avoid automatic readings of unusually solid block symbols. Require
    // each stem to be narrower than one quarter of the estimated cap height.
    hi * w < h * 0.25
        && lo > 0.035
        && lo > 0.55 * hi
        && top >= 0.28
        && bottom <= 0.72
        && bottom >= top
        && bottom - top <= 0.28
}

fn retry_initial(
    engine: &mut Engine,
    p: &[Needle],
    first: &Value,
    base: &mut Value,
) -> Result<Option<Value>, String> {
    let line = &first["lines"][0];
    let Some(word) = line["text"].as_str() else {
        return Ok(None);
    };
    if word != "LHH" || !upright_h(p) {
        return Ok(None);
    }
    let mut votes = Vec::new();
    for (left, right) in [('N', 'H'), ('T', 'N')] {
        let v = engine
            .raw_read_needles(&frame(p, left, right))
            .map_err(|e| e.to_string())?;
        base["crops"] =
            json!(base["crops"].as_u64().unwrap_or(0) + v["crops"].as_u64().unwrap_or(0));
        let Some(c) = char_vote(&v, left, right) else {
            return Ok(None);
        };
        let line = &v["lines"][0];
        if c["char"] != "H"
            || c["confidence"].as_f64().unwrap_or(0.) < 0.94
            || line["quality"].as_f64().unwrap_or(0.) < 0.93
            || line["lettering"].as_f64().unwrap_or(0.) < 0.2
            || line["legibility"].as_f64().unwrap_or(0.) < 0.4
            || line["art_score"].as_f64().unwrap_or(10.) > 0.95
        {
            return Ok(None);
        }
        votes.push(c);
    }
    let mut line = assemble(p, &[0..p.len()], &votes[0], &votes[1]);
    line["method"] = json!("confirmed_initial");
    Ok(Some(line))
}

// An isolated arc is ambiguous. Use terminal position and
// the ink in the middle third to distinguish a possible capital C.
// Both framed readings must independently support lettering as well.
fn initial_profile(p: &[Needle], ch: &str) -> bool {
    let [x0, y0, w, h] = extent(p);
    if p.len() < 48 || h < 60. || w < 0.50 * h || w > 0.98 * h {
        return false;
    }
    let (mut mid_left, mut mid_right) = (1f64, 0f64);
    let (mut near_top, mut near_bottom, mut left_tip) = (0f64, 0f64, 1f64);
    let mut middle = 0;
    for &(x, y, _) in p {
        let (u, v) = ((x as f64 - x0) / w, (y as f64 - y0) / h);
        if (0.35..=0.60).contains(&v) {
            mid_left = mid_left.min(u);
            mid_right = mid_right.max(u);
            middle += 1;
        }
        if v < 0.30 {
            near_top = near_top.max(u);
        }
        if v > 0.70 {
            near_bottom = near_bottom.max(u);
        }
        if u < 0.15 {
            left_tip = left_tip.min(v);
        }
    }
    if middle < 6 || near_top < 0.80 || near_bottom < 0.80 {
        return false;
    }
    ch == "C" && mid_left < 0.08 && mid_right < 0.38 && left_tip < 0.32
}

// A spacing or initial correction only promotes an existing reading.
// The optical winner remains available for the sew-back check.
fn promote(line: &mut Value, text: &str, reason: &str) -> bool {
    let Some(choices) = line["top3"].as_array_mut() else {
        return false;
    };
    let Some(i) = choices.iter().position(|v| v["text"] == text) else {
        return false;
    };
    if i == 0
        || choices.iter().any(|x| {
            x["text"]
                .as_str()
                .unwrap_or("")
                .chars()
                .filter(|v| !v.is_whitespace())
                .count()
                <= 3
        })
    {
        return false;
    }
    let mut selected = choices.remove(i);
    selected["reason"] = json!(reason);
    choices.insert(0, selected);
    line["text"] = json!(text);
    line["review"] = json!(true);
    true
}

fn letter_ink(letter: &Value, p: &[Needle]) -> Option<Vec<(f64, f64)>> {
    let mut out = Vec::new();
    for range in letter["stitches"].as_array()? {
        let a = range[0].as_u64()? as usize;
        let b = range[1].as_u64()? as usize;
        out.extend(p.get(a..b)?.iter().map(|v| (v.0 as f64, v.1 as f64)));
    }
    (!out.is_empty()).then_some(out)
}

fn ink_bounds(pts: &[(f64, f64)]) -> [f64; 4] {
    pts.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[a, b, c, d], &(x, y)| [a.min(x), b.min(y), c.max(x), d.max(y)],
    )
}

// Only a lower-case ascender with the same physical pen width, top
// and baseline supports a lower-case reading of a straight first stroke.
fn matching_stem(line: &Value, p: &[Needle]) -> Option<bool> {
    let letters = line["letters"].as_array()?;
    let stem = letter_ink(&letters[0], p)?;
    let [left, top, right, bottom] = ink_bounds(&stem);
    let h = bottom - top;
    let w = right - left;
    if stem.len() < 10 || w <= 2. || h < 35. || w > 0.21 * h {
        return Some(false);
    }
    let band = |pts: &[(f64, f64)], lo: f64, hi: f64| {
        let xs: Vec<_> = pts
            .iter()
            .copied()
            .filter(|q| q.1 >= lo && q.1 <= hi)
            .collect();
        if xs.len() < 4 {
            return 0.;
        }
        let [l, _, r, _] = ink_bounds(&xs);
        r - l
    };
    if band(&stem, top + 0.25 * h, top + 0.75 * h) < 0.90 * w {
        return Some(false);
    }
    let mut found = false;
    for q in letters.iter().skip(1) {
        if !matches!(q["char"].as_str(), Some("b" | "d" | "h" | "k" | "l")) {
            continue;
        }
        let pts = letter_ink(q, p)?;
        if pts.len() < 10 {
            continue;
        }
        let [_, a, _, b] = ink_bounds(&pts);
        let pen = band(&pts, a, a + 0.19 * (b - a));
        if (pen - w).abs() > 0.01 {
            continue;
        }
        if top - a > 0.025 * h {
            return Some(false);
        }
        if (top - a).abs() <= 1. && (bottom - b).abs() <= (0.02 * h).max(1.) {
            found = true;
        }
    }
    Some(found)
}

// Compare the ambiguous stem with the median x-height and separate
// ascenders on this line. An initial extending above the x-height by
// too much for a capital is plausible as a lower-case ascender, but
// only when the independent context map or another ascender agrees.
fn relative_stem(line: &Value, p: &[Needle], margin: f64, context: f64) -> Option<&'static str> {
    let letters = line["letters"].as_array()?;
    let points = letter_ink(letters.first()?, p)?;
    let [left, top, right, bottom] = ink_bounds(&points);
    let h = bottom - top;
    let width = right - left;
    if h < 35. || width < 2. {
        return None;
    }
    let mut body = Vec::new();
    let mut tall = Vec::new();
    let mut rise = Vec::new();
    for letter in letters.iter().skip(1) {
        let pts = letter_ink(letter, p)?;
        let [_, lo, _, hi] = ink_bounds(&pts);
        let ratio = (hi - lo) / h;
        if pts.len() < 8 || ratio <= 0.35 {
            continue;
        }
        match letter["char"].as_str()?.chars().next()? {
            c if "bdhkl".contains(c) => {
                tall.push(ratio);
                rise.push(lo - top);
            }
            c if "aeconmuvxrzs".contains(c) => body.push(ratio),
            _ => {}
        }
    }
    let median = |mut v: Vec<f64>| {
        if v.is_empty() {
            return 0.;
        }
        v.sort_unstable_by(f64::total_cmp);
        (v[(v.len() - 1) / 2] + v[v.len() / 2]) * 0.5
    };
    let body = median(body);
    if !(0.52..0.92).contains(&body) {
        return None;
    }
    let tall = median(tall);
    let text = line["text"].as_str()?;
    let next = text.as_bytes()[1] as char;
    let vowel = "aeiouy".contains(next);
    if text.starts_with('I') && vowel {
        let low = body <= 0.70 && context + 0.5 * margin < -1. && tall < 1.03 && width > 0.25 * h;
        let same = body <= 0.73
            && margin < 1.5
            && context < 0.5
            && (tall - 1.).abs() < 0.015
            && width < 0.22 * h
            && median(rise).abs() <= 1.;
        if low || same {
            return Some("l");
        }
    } else if text.starts_with('l') {
        let high = width >= 0.2 * h && context > -0.9 && (1.01..1.25).contains(&tall);
        if high || (!vowel && next != 'l') {
            return Some("I");
        }
    }
    None
}

fn initial_choice(line: &mut Value, p: &[Needle]) {
    let Some(signal) = line.as_object_mut().and_then(|q| q.remove("stem_evidence")) else {
        return;
    };
    let (Some(margin), Some(context)) = (signal[0].as_f64(), signal[1].as_f64()) else {
        return;
    };
    if margin.abs() >= 2.5
        || line["baseline"]["kind"] != "straight"
        || line["top3"][0]["reason"].is_string()
    {
        return;
    }
    let Some(text) = line["text"].as_str() else {
        return;
    };
    if text.len() < 4 || !text.is_ascii() || !text.bytes().skip(1).all(|v| v.is_ascii_lowercase()) {
        return;
    }
    let next = match text.as_bytes()[0] {
        b'I' if context < -0.50 && matching_stem(line, p) == Some(true) => "l",
        b'l' if context > 1.25 && matching_stem(line, p) == Some(false) => "I",
        _ => match relative_stem(line, p, margin, context) {
            Some(ch) => ch,
            None => return,
        },
    };
    let corrected = format!("{next}{}", &text[1..]);
    let Some(conf) = line["letters"][0]["top3"]
        .as_array()
        .and_then(|v| v.iter().find(|x| x["char"] == next))
        .and_then(|x| x["confidence"].as_f64())
    else {
        return;
    };
    if promote(line, &corrected, "stem_context") {
        line["letters"][0]["char"] = json!(next);
        line["letters"][0]["confidence"] = json!(conf);
    }
}

// Compare the previous word gap with the break before a number.
// For an overhanging crossbar, also measure the open lower part.
fn numeric_gap(line: &mut Value, p: &[Needle], score: Option<f64>) -> Option<()> {
    let text = line["text"].as_str()?;
    let n = text.len();
    let digits = text.bytes().rev().take_while(u8::is_ascii_digit).count();
    if n < 7 || !text.is_ascii() || !(2..=4).contains(&digits) {
        return None;
    }
    let start = n - digits;
    let spaced = text.as_bytes()[start - 1] == b' ';
    let end = start - usize::from(spaced);
    let (first, last) = text[..end].split_once(' ')?;
    if first.len() < 2
        || last.len() < 2
        || !first.bytes().all(|v| v.is_ascii_alphabetic())
        || !last.bytes().all(|v| v.is_ascii_lowercase())
    {
        return None;
    }
    let crossbar_candidate = last.ends_with(['f', 't']) && (digits == 2 || last.ends_with('f'));
    if !spaced && !crossbar_candidate && digits != 4 {
        return None;
    }
    let letters = line["letters"].as_array()?;
    if letters.len() != n {
        return None;
    }
    let h = line["height_mm"].as_f64()? * 10.;
    if h <= 0. {
        return None;
    }
    let center = |j: usize| -> Option<f64> {
        let [x, _, r, _] = ink_bounds(&letter_ink(&letters[j], p)?);
        Some((x + r) * 0.5)
    };
    let [_, y0, _, dy] = extent(p);
    let pivot = y0 + dy * 0.5;
    let width = |i, j| -> Option<f64> {
        let lo = center(i)?;
        let hi = center(j)?;
        if hi <= lo {
            return None;
        }
        let mut best = 0_f64;
        for slope in [-0.12, 0., 0.15, 0.25, 0.35, 0.45, 0.55, 0.65, 0.75] {
            let mut positions = vec![lo, hi];
            positions.extend(
                p.iter()
                    .map(|q| q.0 as f64 + slope * (q.1 as f64 - pivot))
                    .filter(|&x| x > lo && x < hi),
            );
            positions.sort_unstable_by(f64::total_cmp);
            for z in positions.windows(2) {
                best = best.max(z[1] - z[0]);
            }
        }
        Some(best)
    };
    let reference = width(first.len() - 1, first.len() + 1)?;
    let a = letter_ink(&letters[end - 1], p)?;
    let b = letter_ink(&letters[start], p)?;
    let [_, low, _, high] = ink_bounds(&b);
    let tall = high - low;
    let delta = center(start)? - center(end - 1)?;
    if tall <= 0. || delta <= 0. {
        return None;
    }
    let gap = |lo: f64, hi: f64| {
        let mut best = f64::NEG_INFINITY;
        for s in [0., 0.25, 0.5, 0.75] {
            let run = |&(x, y): &(f64, f64)| {
                (y >= low + lo * tall && y <= low + hi * tall).then_some(x + s * y)
            };
            let l = a.iter().filter_map(run).fold(f64::NEG_INFINITY, f64::max);
            let r = b.iter().filter_map(run).fold(f64::INFINITY, f64::min);
            if l.is_finite() && r.is_finite() {
                best = best.max(r - l)
            }
        }
        best
    };

    // An f can overhang the digit even with a word break. Compare
    // the largest empty strip with the first word gap, adding the
    // clearance between the lower strokes as independent evidence.
    let separation = width(end - 1, start)?;
    let lower_edge = gap(0.55, 0.98);
    // Only treat this as an overhang when the f actually projects
    // over the digit by a tenth of the estimated letter height.
    let overlap = ink_bounds(&a)[2] - ink_bounds(&b)[0];
    let overhang = last.ends_with('f')
        && overlap > 0.10 * h
        && lower_edge.is_finite()
        && separation + 0.5 * lower_edge > 0.9 * reference + 0.06 * h;
    if spaced {
        if overhang
            || (last.ends_with('f') && delta > 0.80 * h && delta > reference)
            || (digits != 2
                && !(separation < 0.10 * h
                    && lower_edge < 0.15 * h
                    && separation < 0.35 * reference))
            || !letters[end]["stitches"].as_array()?.is_empty()
            || separation >= 0.50 * reference
        {
            return None;
        }
        let joined = format!("{}{}", &text[..end], &text[start..]);
        if promote(line, &joined, "narrow_code_gap") {
            line["letters"].as_array_mut()?.remove(end);
        }
    } else {
        let lower = gap(0.55, 0.95);
        let full = gap(-2., 2.);
        let crossbar = digits == 2
            && delta > 0.70 * h
            && delta > 1.6 * reference
            && lower > 0.33 * h
            && lower < delta
            && full.is_finite()
            && full < 0.08 * h;
        // A four-digit suffix can form a separate block in any typeface.
        let matching_gap = digits == 4
            && lower_edge.is_finite()
            && ((separation > 0.18 * h && separation >= 0.95 * reference && lower_edge > 0.35 * h)
                || (last.ends_with('f')
                    && separation > 0.15 * h
                    && separation > 0.45 * reference
                    && lower_edge > 0.48 * h));
        if !crossbar && !overhang && !matching_gap {
            return None;
        }
        let word = format!("{} {}", &text[..end], &text[end..]);
        let mid = |k: usize| -> Option<f64> {
            Some(
                (letters[end - 1]["baseline_mm"][k].as_f64()?
                    + letters[end]["baseline_mm"][k].as_f64()?)
                    * 0.5,
            )
        };
        let confidence = score?;
        let marker = json!({"char":" ","confidence":confidence,"top3":[{"char":" ","confidence":confidence}],"baseline_mm":[mid(0)?,mid(1)?],"stitches":[]});
        if promote(
            line,
            &word,
            if crossbar {
                "crossbar_gap"
            } else if matching_gap {
                "matching_gap"
            } else {
                "lower_stroke_gap"
            },
        ) {
            line["letters"].as_array_mut()?.insert(end, marker);
        }
    }
    Some(())
}

// Check for a row of ornaments using learned artwork scores. Similar
// or identical symbols also need a measurable size mismatch unless
// the five independent scores agree on a varied string.
fn decorative_row(line: &Value, score: &Value, p: &[Needle]) -> Option<bool> {
    let word = line["text"].as_str()?;
    if !(2..=4).contains(&word.len()) || !word.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    // Allow for rounding of the five half-precision filters.
    let mean = score[0].as_f64()? + 0.002;
    let low = score[1].as_f64()? + 0.002;
    let art = line["art_score"].as_f64()?;
    if !word.bytes().all(|b| b == word.as_bytes()[0]) {
        if mean >= 0.85
            && low >= 0.65
            && art > 0.50
            && line["art_fraction"].as_f64()? >= 0.55
            && line["lettering"].as_f64()? < 0.
        {
            return Some(true);
        }
        // A row of icons can look like lettering when read upside down.
        // The inferred order must contradict every consecutive stitch span.
        // Reversed sewing alone never rules out text.
        if art >= 1.5
            && line["art_fraction"].as_f64()? >= 0.80
            && line["prior_art_score"].as_f64()? >= 1.5
            && line["prior_art_fraction"].as_f64()? >= 0.85
            && line["lettering"].as_f64()? < -0.50
            && line["legibility"].as_f64()? < -0.50
            && line["quality"].as_f64()? < 0.98
            && line["baseline"]["kind"] == "straight"
        {
            let letters = line["letters"].as_array()?;
            if letters.len() == word.len()
                && letters.windows(2).all(|ab| {
                    let start = ab[0]["stitches"][0][0].as_u64();
                    let end = ab[1]["stitches"]
                        .as_array()
                        .and_then(|v| v.last())
                        .and_then(|v| v[1].as_u64());
                    start.zip(end).is_some_and(|(s, e)| s >= e)
                })
            {
                return Some(true);
            }
        }
        // Repeated ornaments can alternate between a digit and a similar
        // letter, or between cases. Require the same competing readings at
        // each position and a physical size disagreement below.
        let mixed = word.bytes().any(|b| b.is_ascii_digit())
            && word.bytes().any(|b| b.is_ascii_alphabetic());
        let case_only = word
            .bytes()
            .all(|b| b.eq_ignore_ascii_case(&word.as_bytes()[0]));
        if !(mixed || case_only)
            || line["legibility"].as_f64()? >= -0.5
            || line["lettering"].as_f64()? >= -0.5
            || art < 0.80
            || line["art_fraction"].as_f64()? < 0.85
        {
            return None;
        }
        for letter in line["letters"].as_array()? {
            let guesses = letter["top3"].as_array()?;
            if !word.bytes().all(|b| {
                guesses
                    .iter()
                    .any(|v| v["char"].as_str().is_some_and(|s| s.as_bytes() == [b]))
            }) {
                return None;
            }
        }
    } else if mean < 0.70 || low < 0.50 || art <= 0.22 {
        return None;
    }
    let letters = line["letters"].as_array()?;
    if letters.len() != word.len() {
        return None;
    }
    let mut smallest = [f64::INFINITY; 2];
    let mut largest = [0.0_f64; 2];
    for v in letters {
        let pts = letter_ink(v, p)?;
        if pts.len() < 10 {
            return None;
        }
        let [a, b, c, d] = ink_bounds(&pts);
        let size = [c - a, d - b];
        for i in 0..2 {
            smallest[i] = smallest[i].min(size[i]);
            largest[i] = largest[i].max(size[i]);
        }
    }
    Some(smallest[0] < 0.85 * largest[0] || smallest[1] < 0.90 * largest[1])
}

// A vote must also survive the existing case and artwork decisions.
// Move only a complete alternative, preserving letter coordinates.
fn optical_initial(line: &mut Value) -> Option<()> {
    let vote = line.as_object_mut()?.remove("initial_vote")?;
    let old = vote[0].as_str()?;
    let new = vote[1].as_str()?;
    if line["text"] != old || line["top3"][0]["reason"].is_string() {
        return None;
    }
    let ch = new.get(..1)?;
    let lead = &line["letters"][0];
    let before = lead["confidence"].as_f64()?;
    let after =
        lead["top3"].as_array()?.iter().find(|v| v["char"] == ch)?["confidence"].as_f64()?;
    if after <= 0. || (after / before.max(1e-8)).ln() * 1.55 <= -1.7 {
        return None;
    }
    if promote(line, new, "initial_shape") {
        line["letters"][0]["char"] = json!(ch);
        line["letters"][0]["confidence"] = json!(after);
    }
    Some(())
}

// A group of uneven icons can read as short lettering when the
// reader turns it upside down. Reversed sewing alone is common in
// monograms. Require both artwork estimates and a height mismatch.
fn reversed_icons(line: &Value, p: &[Needle]) -> Option<bool> {
    let word = line["text"].as_str()?;
    if !(2..=4).contains(&word.len())
        || !word.bytes().all(|b| b.is_ascii_alphanumeric())
        || line["art_fraction"].as_f64()? < 0.90
        || line["prior_art_fraction"].as_f64()? < 0.90
        || line["art_score"].as_f64()? < 1.50
        || line["prior_art_score"].as_f64()? < 1.25
    {
        return None;
    }
    let letters = line["letters"].as_array()?;
    if letters.len() != word.len() {
        return None;
    }
    let mut limit = p.len() as u64;
    let (mut shortest, mut tallest) = (f64::INFINITY, 0.0_f64);
    for letter in letters {
        let mut start = limit;
        let ranges = letter["stitches"].as_array()?;
        for range in ranges {
            let a = range[0].as_u64()?;
            let b = range[1].as_u64()?;
            if a >= b || b > limit {
                return None;
            }
            start = start.min(a);
        }
        limit = start;
        let pts = letter_ink(letter, p)?;
        if pts.len() < 10 {
            return None;
        }
        let [_, y0, _, y1] = ink_bounds(&pts);
        shortest = shortest.min(y1 - y0);
        tallest = tallest.max(y1 - y0);
    }
    Some(shortest < 0.92 * tallest)
}

#[cfg(test)]
mod ornament_tests {
    use super::*;
    #[test]
    fn reverse_order_is_insufficient() {
        let mut p: Vec<Needle> = (0..10).map(|i| (100, i * 10, 0)).collect();
        p.extend((0..10).map(|i| (0, i * 10, 0)));
        let mut row = json!({"text":"AB","art_fraction":0.95,"prior_art_fraction":0.93,
    "art_score":2.2,"prior_art_score":2.0,"letters":[{"stitches":[[10,20]]},{"stitches":[[0,10]]}]});
        assert_ne!(reversed_icons(&row, &p), Some(true));
        p[9].1 = 160;
        assert_eq!(reversed_icons(&row, &p), Some(true));
        row["letters"].as_array_mut().unwrap().reverse();
        assert_ne!(reversed_icons(&row, &p), Some(true));
        row["letters"].as_array_mut().unwrap().reverse();
        row["art_fraction"] = json!(0.30);
        assert_ne!(reversed_icons(&row, &p), Some(true));
    }
}

// Distinguish word separation from uniform tracking. Project the needle
// points along five slants. Use the widest empty strip between successive
// glyph centres, in units of the local letter height.
fn relative_spacing(line: &mut Value, p: &[Needle]) -> Option<()> {
    let text = line["text"].as_str()?;
    if !text.is_ascii()
        || text.len() > 40
        || p.len() > 35000
        || text.trim() != text
        || text.contains("  ")
        || !text.contains(' ')
    {
        return None;
    }
    // The dedicated numeric reader owns the spacing of phrases with a
    // number after two or more words. Preserve both its alternatives.
    if text.as_bytes().last()?.is_ascii_digit()
        && text
            .split_whitespace()
            .filter(|w| w.bytes().any(|x| x.is_ascii_alphabetic()))
            .count()
            >= 2
    {
        return None;
    }
    let letters = line["letters"].as_array()?;
    if letters.len() != text.len()
        || text
            .bytes()
            .any(|a| a != b' ' && !a.is_ascii_alphanumeric())
    {
        return None;
    }
    let idx: Vec<_> = text
        .bytes()
        .enumerate()
        .filter_map(|(i, b)| (b != b' ').then_some(i))
        .collect();
    if idx.len() < 4 || idx.len() > 32 {
        return None;
    }
    let h = line["height_mm"].as_f64()? * 10.;
    if h <= 0. || p.is_empty() {
        return None;
    }
    let mut pos = Vec::new();
    for &i in &idx {
        let [l, _, r, _] = ink_bounds(&letter_ink(&letters[i], p)?);
        pos.push(0.5 * (l + r) / h);
    }
    let advance: Vec<_> = pos.windows(2).map(|a| a[1] - a[0]).collect();
    if advance.iter().any(|&v| v <= 0.) {
        return None;
    }
    let mut clear = vec![0_f64; advance.len()];
    let cy = p.iter().map(|v| v.1 as f64).sum::<f64>() / p.len() as f64;
    let mut ink = Vec::with_capacity(p.len());
    for slope in [-0.15, 0., 0.2, 0.4, 0.6] {
        ink.clear();
        ink.extend(
            p.iter()
                .map(|v| (v.0 as f64 + slope * (v.1 as f64 - cy)) / h),
        );
        ink.sort_unstable_by(f64::total_cmp);
        let mut j = 0;
        for (k, z) in pos.windows(2).enumerate() {
            let mut last = z[0];
            while j < ink.len() && ink[j] < z[1] {
                let x = ink[j];
                j += 1;
                if x > last {
                    clear[k] = clear[k].max(x - last);
                    last = x;
                }
            }
            clear[k] = clear[k].max(z[1] - last);
        }
    }
    let spaced = |k: usize| idx[k + 1] - idx[k] == 2;
    let regular: Vec<_> = (0..clear.len()).filter(|&k| !spaced(k)).collect();
    if regular.len() < 2 {
        return None;
    }
    let median = |v: &[f64], refs: &[usize]| {
        let mut t: Vec<_> = refs.iter().map(|&i| v[i]).collect();
        t.sort_unstable_by(f64::total_cmp);
        (t[t.len() / 2] + t[(t.len() - 1) / 2]) * 0.5
    };
    let tracking = median(&clear, &regular);
    let step = median(&advance, &regular);
    // Widely tracked type can fool the optical space classifier. Require
    // agreement between the empty strip and the centre-to-centre step.
    if tracking > 0.20 {
        let mut removed = Vec::new();
        for (k, &gap) in clear.iter().enumerate() {
            if spaced(k) && gap < tracking + 0.15 && advance[k] < step + 0.16 {
                let j = idx[k] + 1;
                if letters[j]["stitches"].as_array()?.is_empty() {
                    removed.push(j);
                }
            }
        }
        if !removed.is_empty() {
            let target: String = text
                .chars()
                .enumerate()
                .filter_map(|(i, ch)| (!removed.contains(&i)).then_some(ch))
                .collect();
            if line["top3"].as_array()?.iter().any(|v| {
                v["text"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .filter(|ch| !ch.is_whitespace())
                    .count()
                    <= 3
            }) {
                return None;
            }
            let opts = line["top3"].as_array_mut()?;
            if !opts.iter().any(|v| v["text"] == target) {
                if opts.len() >= 3
                    && opts[0]["log_score"].as_f64()? - opts[2]["log_score"].as_f64()? < 2.5
                {
                    return None;
                }
                opts.truncate(2);
                opts.push(json!({"text":target,"log_score":null,"reason":"tracking"}));
            }
            if promote(line, &target, "tracking") {
                for j in removed.into_iter().rev() {
                    line["letters"].as_array_mut()?.remove(j);
                }
            }
            return Some(());
        }
    }
    None
}
