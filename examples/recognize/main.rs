//! Experimental stitch-to-artwork conversion. Run with --help for usage.
use anyhow::{Context, Result, ensure};
use clap::Parser;
use std::io::Write;
use std::path::PathBuf;
use zigzag::{document::Document, params::Kind};
mod compare;

#[derive(Parser)]
#[command(about = "Infer editable ZigZag circles and paths from a machine file (experimental)")]
struct Args {
    /// PES, PEC, DST, EXP, JEF or VP3 file
    input: PathBuf,
    /// A *new* ZigZag SVG file
    #[arg(
        short,
        long,
        required_unless_present = "compare",
        conflicts_with = "compare"
    )]
    out: Option<PathBuf>,
    /// Measure a previously traced or edited SVG against the input, without writing
    #[arg(long)]
    compare: Option<PathBuf>,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let ext = args
        .input
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    ensure!(
        matches!(ext.as_str(), "pes" | "pec" | "dst" | "exp" | "jef" | "vp3"),
        "expected a machine stitch file"
    );
    let original = Document::open(&args.input)?;
    let input_plan = original.plan();
    let file = args
        .out
        .as_ref()
        .or(args.compare.as_ref())
        .context("specify --out or --compare")?;
    ensure!(
        file.extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("svg")),
        "expected a .svg file"
    );
    let doc = if args.compare.is_some() {
        Document::open(file)?
    } else {
        let trace = original.trace_stitches()?;
        for r in &trace.runs {
            if let Some(doubt) = r.doubt {
                println!("to check: objects {:?}, {doubt:?}", r.objects);
            }
        }
        trace.doc
    };
    let plan = doc.plan();
    let manual = doc
        .shapes
        .iter()
        .filter(|s| s.params.kind == Some(Kind::Manual))
        .count();
    let paths = doc.all_edit_paths();
    let anchors: usize = paths
        .iter()
        .flatten()
        .flatten()
        .map(|p| p.anchors.len())
        .sum();
    println!(
        "{} input points → {} editable, {manual} manual, {anchors} total anchors → {} replanned stitches",
        input_plan.stitch_count(),
        doc.shapes.len() - manual,
        plan.stitch_count()
    );
    for (i, shape) in doc.shapes.iter().enumerate() {
        println!(
            "  {}  {} anchors  {} stitches",
            shape.id,
            paths[i]
                .iter()
                .flatten()
                .map(|p| p.anchors.len())
                .sum::<usize>(),
            plan.per_shape[i]
        );
    }
    for (_, note) in &plan.notes {
        eprintln!("{note}");
    }
    if args.compare.is_some() {
        compare::report(&input_plan, &plan)?;
    } else {
        let svg = doc.to_svg()?;
        let mut dest = std::fs::File::create_new(file)
            .with_context(|| format!("creating {}", file.display()))?;
        dest.write_all(svg.as_bytes())?;
    }
    Ok(())
}
