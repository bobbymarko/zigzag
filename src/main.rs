use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::time::Instant;
use zigzag::checks::{self, Level};
use zigzag::design::Design;
use zigzag::document::Document;
use zigzag::formats::preview;
use zigzag::params::FABRICS;

#[derive(Parser)]
#[command(
    name = "zigzag",
    version,
    about = "SVG → embroidery (PES, DST, Brother Skitch)"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Convert an SVG, a machine file or a PNG, JPEG, WebP, GIF, BMP or TIFF logo (traced first). Output format comes from each file extension:
    /// .pes .dst .exp .jef .vp3 .pec .pen (Skitch stream), .svg or .png (stitch preview), .html (worksheet).
    Convert {
        input: PathBuf,
        #[arg(short, long = "out", required = true)]
        out: Vec<PathBuf>,
        /// Write every machine format at once (PES, DST, EXP with its
        /// .INF, JEF, VP3, PEC) into the folder `-o` names, or into a zip
        /// if it ends in .zip, each file named after the design, with a
        /// README.txt saying which machines read which file, the
        /// worksheet (HTML) and a preview PNG.
        #[arg(long)]
        all: bool,
        /// With --all: only the machine files and the README, no
        /// worksheet or preview.
        #[arg(long, requires = "all")]
        no_extras: bool,
        /// The design at the size of each of these hoops, in mm
        /// (100x100,130x180,200x200): scaled to fill it, its stitches
        /// worked out again. `-o` is one .zip: every machine format, each
        /// size in a folder of its own, or with --size-format one.
        #[arg(long, value_name = "HOOPS", value_delimiter = ',', value_parser = parse_hoop, conflicts_with_all = ["all", "objects", "hoop"])]
        sizes: Vec<(f64, f64)>,
        /// With --sizes: only this machine format (pes, dst, …).
        #[arg(long, value_name = "FORMAT", requires = "sizes")]
        size_format: Option<String>,
        /// The hoop for previews and checks, in mm: WIDTHxHEIGHT (130x180)
        /// or one number for a square. Default: the hoop saved in the file
        /// (100 × 100 if none).
        #[arg(long, value_parser = parse_hoop)]
        hoop: Option<(f64, f64)>,
        /// Beside each machine file, write FILE.objects.json: which object
        /// each stitch, jump and trim in it is for.
        #[arg(long)]
        objects: bool,
        /// Place another file in the design, as File › Import does: a
        /// machine file (PES, PEC, DST, EXP, JEF, VP3, ZHS or CSE) at the size it was
        /// digitized, or an SVG or image. Centered in the hoop, or FILE@X,Y
        /// for a center X mm right of and Y mm below the hoop's. Repeat for
        /// more; each is sewn after the ones before.
        #[arg(long, value_name = "FILE[@X,Y]", value_parser = parse_place)]
        place: Vec<(PathBuf, Option<(f64, f64)>)>,
        #[command(flatten)]
        settings: SettingsArgs,
    },
    /// Sew a photo as it is, light and dark, where `convert` would trace
    /// it into flat shapes: one thread in rows across the picture, wide
    /// where the photo is dark and thinning to a running stitch where
    /// it's light (Wilcom's Photo Flash). Output as for `convert`.
    Photo {
        input: PathBuf,
        #[arg(short, long = "out", required = true)]
        out: Vec<PathBuf>,
        /// Width of the sewn picture, mm. Default: as big as fits 80% of
        /// the hoop both ways.
        #[arg(long, value_name = "MM")]
        width: Option<f64>,
        /// Which way the rows run, degrees (0 = across, 90 = up and down).
        #[arg(long, value_name = "DEG", default_value_t = 0.0, allow_hyphen_values = true)]
        angle: f64,
        /// How far apart the rows are, mm (0.8 to 4): closer shows more
        /// of the photo, in more stitches.
        #[arg(long, value_name = "MM", default_value_t = 1.6)]
        spacing: f64,
        /// Starker (to 100) or flatter (to -100) than the photo.
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        contrast: f64,
        /// For dark cloth and a light thread: the thread is the photo's
        /// light.
        #[arg(long)]
        dark_fabric: bool,
        /// Thread color, RRGGBB.
        #[arg(long, value_name = "RRGGBB")]
        thread: Option<String>,
        /// The zigzag's spacing along a row, mm (a satin's).
        #[arg(long, value_name = "MM", default_value_t = 0.45)]
        density: f64,
        /// How coverage follows the photo's darkness: 1 in proportion,
        /// more sews the midtones heavier (to 3).
        #[arg(long, default_value_t = 1.0)]
        gamma: f64,
        /// Leave the photo's background bare and sew its subject alone:
        /// what's see-through in it, or the plain surround its edges are in.
        #[arg(long)]
        remove_background: bool,
        /// How unlike its edges the photo can be and still be background
        /// (0 to 1): more takes more of it away.
        #[arg(long, default_value_t = 0.3)]
        background_tolerance: f64,
        /// The hoop for previews and checks, as for `convert`.
        #[arg(long, value_parser = parse_hoop)]
        hoop: Option<(f64, f64)>,
        #[command(flatten)]
        settings: SettingsArgs,
    },
    /// Check a design against stitch limits (a stitch-limits file, see
    /// docs/stitch-limits.md): prints what's outside them and exits 1 if
    /// anything is an error or a warning, 0 if it's within them.
    Check {
        input: PathBuf,
        /// Report notes too, and fail on them.
        #[arg(long)]
        strict: bool,
        #[command(flatten)]
        settings: SettingsArgs,
    },
    /// Print stitch statistics and design checks for an SVG.
    Info {
        input: PathBuf,
        #[command(flatten)]
        settings: SettingsArgs,
    },
    /// List fabric presets.
    Fabrics,
    /// List the machines a design can be set up for (`--machine`).
    Machines,
    /// List the Skitch conversation in a Bluetooth recording of Artspira
    /// (iPhone PacketLogger .pklg, or Android btsnoop_hci.log), to work out
    /// undocumented commands such as the machine settings.
    Capture {
        file: PathBuf,
        /// Also the upload's data chunks and the status polling.
        #[arg(long)]
        all: bool,
        /// Every ATT write, read and notification, not just the Skitch's.
        #[arg(long)]
        raw: bool,
    },
    /// Send to a Brother or Baby Lock machine with Wireless LAN (as Brother's
    /// Design Database Transfer does), over this computer's network.
    Wlan {
        #[command(subcommand)]
        cmd: WlanCmd,
    },
    /// Send to a USB stick, or a machine plugged in by its USB cable that
    /// shows up as a drive.
    Usb {
        #[command(subcommand)]
        cmd: UsbCmd,
    },
    /// Talk to a Brother Skitch (PP1) over Bluetooth.
    Skitch {
        #[command(subcommand)]
        cmd: SkitchCmd,
        /// Only connect to a machine whose Bluetooth name contains this.
        #[arg(long, global = true)]
        name: Option<String>,
        /// Seconds to scan for the machine.
        #[arg(long, global = true, default_value_t = 10)]
        scan: u64,
    },
}

/// Override settings saved in the file.
#[derive(clap::Args)]
struct SettingsArgs {
    /// Fabric preset (see `zigzag fabrics`).
    #[arg(long)]
    fabric: Option<String>,
    /// The machine the design is for (see `zigzag machines`): the design
    /// goes in the machine's default hoop unless it's already in one of
    /// its hoops.
    #[arg(long)]
    machine: Option<String>,
    /// No stitch shorter than this, mm (0.1 to 1): for machines that drop
    /// short stitches. Default: what the file or the machine says.
    #[arg(long, value_name = "MM")]
    min_stitch: Option<f64>,
    /// Lock stitches: none, or STYLE:MM:COUNT with style back or triangle
    /// (back:0.4:4 is the usual). Default: what the file or the machine says.
    #[arg(long, value_name = "LOCK")]
    lock: Option<String>,
    /// Check by the limits in this stitch-limits file (a shop's, or one
    /// exported from Settings › Checks): its machine's longest and
    /// shortest stitch and hoops too, where it gives them.
    #[arg(long, value_name = "FILE")]
    limits: Option<PathBuf>,
    /// Warn about satins narrower than this on average, mm (0 to 3; 0
    /// never warns). Default: the limits file's, or 1.
    #[arg(long, value_name = "MM")]
    narrow_satin: Option<f64>,
    /// Cap sewing order: center-out, bottom-up.
    #[arg(long)]
    hat: bool,
    /// Where the thread can't get from one part of an object to the next
    /// out of sight, sew it over the fill already there instead of
    /// cutting it: fewer cuts, and running stitch on top of the fill.
    #[arg(long)]
    over_sewn: bool,
    /// Keep fill stitches underneath overlapping objects.
    #[arg(long)]
    keep_overlaps: bool,
    /// Stitch settings for every object that doesn't set its own, written
    /// as in layer names: pc=0.3 (pull compensation, mm per side),
    /// ul=center (satin underlay), s=0.4 (spacing), l=2.5 (stitch length),
    /// lean=8, even=0, split=6, u=0 and the rest. Several in one quoted
    /// value, or the option again: --set "pc=0.3 ul=center".
    #[arg(long = "set", value_name = "SETTINGS")]
    set: Vec<String>,
}

/// Open a design, with a warning if stitches may be missing from the file.
fn open_design(input: &Path) -> Result<Document> {
    let doc = Document::open(input)?;
    if doc.incomplete {
        eprintln!("warning: {}: {}", input.display(), zigzag::document::INCOMPLETE_FILE);
    }
    Ok(doc)
}

impl SettingsArgs {
    fn open(&self, input: &Path) -> Result<Document> {
        self.apply(open_design(input)?)
    }

    /// These settings, over a document's own.
    fn apply(&self, mut doc: Document) -> Result<Document> {
        if let Some(f) = &self.fabric {
            if zigzag::params::Fabric::by_id(f).is_none() {
                bail!("unknown fabric '{f}' (see `zigzag fabrics`)");
            }
            doc.settings.fabric = f.clone();
        }
        if let Some(m) = &self.machine {
            let Some(p) = zigzag::machine::profile::builtin_named(m) else {
                bail!("unknown machine '{m}' (see `zigzag machines`)");
            };
            p.apply(&mut doc.settings, true);
        }
        if let Some(m) = self.min_stitch {
            if !zigzag::document::MIN_STITCH_MM.contains(&m) {
                bail!("--min-stitch must be from 0.1 to 1 (mm)");
            }
            doc.settings.min_stitch_mm = m;
        }
        if let Some(l) = &self.lock {
            let Some(lock) = zigzag::formats::Lock::parse(l) else {
                bail!(
                    "--lock must be none, back, triangle, or STYLE:MM:COUNT (e.g. triangle:0.5:3)"
                );
            };
            doc.settings.lock = lock;
        }
        if let Some(m) = self.narrow_satin
            && !(0.0..=3.0).contains(&m)
        {
            bail!("--narrow-satin must be from 0 to 3 (mm)");
        }
        if self.hat {
            doc.settings.hat_order = true;
        }
        if self.over_sewn {
            doc.settings.over_sewn = true;
        }
        if self.keep_overlaps {
            doc.settings.remove_overlaps = false;
        }
        if !self.set.is_empty() {
            let all = self.set.join(" ");
            for tok in all.split([' ', ',', ';']).filter(|t| !t.is_empty()) {
                if zigzag::params::Params::parse(tok) == zigzag::params::Params::default() {
                    bail!(
                        "--set: '{tok}' isn't a stitch setting (e.g. pc=0.3, ul=center, s=0.4, lean=8)"
                    );
                }
            }
            // Under every object's own settings, like a layer they're all in.
            let base = zigzag::params::Params::parse(&all);
            for shape in &mut doc.shapes {
                shape.params = base.merged(&shape.params);
            }
        }
        Ok(doc)
    }
}

#[derive(Subcommand)]
enum UsbCmd {
    /// List the USB drives plugged in.
    List,
    /// Write a design to the top of a drive: an SVG, sewn in the format
    /// its machine reads (or --format), or a machine file as it is. An EXP
    /// gets BERNINA's .inf thread colors beside it.
    Send {
        input: PathBuf,
        /// The drive: its name or where it's mounted. Without it, the one
        /// drive plugged in.
        #[arg(long)]
        to: Option<String>,
        /// The machine file to write (pes, dst, exp, jef, vp3, pec). For an
        /// SVG without it: the format of the machine it's set up for, else
        /// PES.
        #[arg(long)]
        format: Option<String>,
        /// Eject the drive afterwards.
        #[arg(long)]
        eject: bool,
    },
}

#[derive(Subcommand)]
enum WlanCmd {
    /// Search this computer's network for machines that take designs.
    Find {
        /// Keep looking for up to this many seconds until one answers: a
        /// machine just switched on can take minutes to join the network.
        #[arg(long, value_name = "SECONDS")]
        wait: Option<u64>,
    },
    /// What a machine says about itself, and its memory.
    Info {
        /// The machine's address (it shows it in Settings, Wireless LAN › Others).
        host: String,
    },
    /// Send a design: an SVG (sewn as PES with its saved settings) or a
    /// .pes, .dst, .phc, .phx or .pen file as it is.
    Send {
        input: PathBuf,
        /// The machine's address. Without it, the one machine found on the
        /// network.
        #[arg(long)]
        to: Option<String>,
    },
}

#[derive(Subcommand)]
enum SkitchCmd {
    /// Show machine model, firmware, hoop size and status.
    Info,
    /// Show status and sewing progress.
    Status,
    /// Read the machine's settings bytes; with --log, add them to a file and
    /// show which bytes changed since the last line in it.
    Settings {
        /// What you changed in Artspira since the last read.
        #[arg(long, default_value = "")]
        label: String,
        #[arg(long)]
        log: Option<PathBuf>,
    },
    /// Convert an SVG and upload it.
    Send {
        input: PathBuf,
        /// Trace the design outline after upload.
        #[arg(long)]
        trace: bool,
        /// Start sewing after upload (and trace).
        #[arg(long)]
        sew: bool,
    },
}

pub fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Convert {
            input,
            out,
            all,
            no_extras,
            sizes,
            size_format,
            hoop,
            objects,
            place,
            settings,
        } => {
            if all && out.len() != 1 {
                bail!("--all writes into one folder or .zip: give one -o");
            }
            if !sizes.is_empty() && out.len() != 1 {
                bail!("--sizes writes one .zip: give one -o");
            }
            let t0 = Instant::now();
            let mut doc = settings.open(&input)?;
            for (file, at) in &place {
                let at = zigzag::document::Placement {
                    center_mm: *at,
                    ..Default::default()
                };
                let added = doc
                    .place_file(file, at)
                    .with_context(|| format!("placing {}", file.display()))?;
                eprintln!("placed {} ({} objects)", file.display(), added.len());
            }
            if !sizes.is_empty() {
                return write_sizes(&doc, &sizes, size_format, &out[0]);
            }
            let hoop = hoop.unwrap_or(doc.settings.hoop);
            let t_load = t0.elapsed();
            let d = doc.plan();
            let t_plan = t0.elapsed() - t_load;
            if all {
                write_all(&doc, &d, &out[0], hoop, !no_extras)?;
            }
            for path in out.iter().filter(|_| !all) {
                write_output(&doc, &d, path, hoop)?;
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                let file = path.file_name().unwrap_or_default().to_string_lossy();
                if objects && let Some(map) = doc.object_map(&d, ext, &file) {
                    let to = Document::object_map_path(path);
                    std::fs::write(&to, serde_json::to_string_pretty(&map)?)?;
                    eprintln!("wrote {}", to.display());
                }
            }
            summary(&d);
            print_checks(&doc, &d, hoop_for(&doc, hoop), &settings.judged_by(&doc)?);
            eprintln!(
                "loaded in {:.1} ms, planned in {:.1} ms, total {:.1} ms",
                ms(t_load),
                ms(t_plan),
                ms(t0.elapsed())
            );
        }
        Cmd::Photo {
            input,
            out,
            width,
            angle,
            spacing,
            contrast,
            dark_fabric,
            thread,
            density,
            gamma,
            remove_background,
            background_tolerance,
            hoop,
            settings,
        } => {
            let mut o = zigzag::photo::FlashOptions {
                angle,
                spacing_mm: spacing,
                contrast,
                dark_fabric,
                density_mm: density,
                gamma,
                remove_background,
                background_tolerance,
                ..Default::default()
            };
            if dark_fabric {
                o.thread = zigzag::photo::LIGHT_THREAD;
            }
            if let Some(t) = &thread {
                let hex = t.trim_start_matches('#');
                let Some(rgb) = (hex.len() == 6)
                    .then(|| u32::from_str_radix(hex, 16).ok())
                    .flatten()
                else {
                    bail!("--thread is a color as RRGGBB (1d2238)");
                };
                o.thread = [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8];
            }
            let bytes = std::fs::read(&input).with_context(|| format!("reading {}", input.display()))?;
            let img = zigzag::trace::Image::decode(&bytes)
                .with_context(|| format!("reading {}", input.display()))?;
            // (In the hoop it's checked against: the one asked for, or the
            // machine's, or the usual one.)
            o.width_mm = match width {
                Some(w) => w,
                None => img.width_for(match hoop {
                    Some(h) => h,
                    None => settings.apply(Document::empty())?.settings.hoop,
                }),
            };
            let photo = zigzag::photo::flash(&img, &o)?;
            let name = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let doc = settings.apply(Document::from_svg(&photo.svg, &name, None)?)?;
            let hoop = hoop.unwrap_or(doc.settings.hoop);
            let d = doc.plan();
            for path in &out {
                write_output(&doc, &d, path, hoop)?;
            }
            eprintln!(
                "photo: {:.1} × {:.1} mm, {} rows",
                photo.width_mm, photo.height_mm, photo.rows
            );
            summary(&d);
            print_checks(&doc, &d, hoop_for(&doc, hoop), &settings.judged_by(&doc)?);
        }
        Cmd::Check { input, strict, settings } => {
            let doc = settings.open(&input)?;
            let d = doc.plan();
            let by = settings.judged_by(&doc)?;
            if let Some(n) = &by.name {
                eprintln!("checking by {n}'s limits");
            }
            let hoop = by.hoop(&d, doc.settings.hoop);
            let (bad, notes) = print_checks(&doc, &d, hoop_for(&doc, hoop), &by);
            if bad > 0 || (strict && notes > 0) {
                eprintln!("{}: outside the limits ({bad} errors and warnings{})", input.display(), if strict { format!(", {notes} notes") } else { String::new() });
                std::process::exit(1);
            }
            eprintln!("{}: within the limits", input.display());
        }
        Cmd::Info { input, settings } => {
            let doc = settings.open(&input)?;
            let d = doc.plan();
            eprintln!(
                "fabric: {}{}{}{}",
                doc.settings.fabric().name,
                if doc.settings.hat_order {
                    ", cap order"
                } else {
                    ""
                },
                if doc.settings.remove_overlaps {
                    ""
                } else {
                    ", overlaps kept"
                },
                settings_note(&doc.settings)
            );
            summary(&d);
            print_checks(&doc, &d, doc.settings.hoop(), &settings.judged_by(&doc)?);
        }
        Cmd::Fabrics => {
            for f in FABRICS {
                println!("{:<15} {}\n{:<15} {}", f.id, f.name, "", f.about);
            }
        }
        Cmd::Machines => {
            for p in zigzag::machine::profile::builtin() {
                println!("{}", machine_lines(p));
            }
        }
        Cmd::Skitch { cmd, name, scan } => skitch(cmd, name, scan)?,
        Cmd::Wlan { cmd } => wlan(cmd)?,
        Cmd::Usb { cmd } => usb(cmd)?,
        Cmd::Capture { file, all, raw } => {
            use zigzag::machine::capture;
            let bytes = std::fs::read(&file)?;
            let atts = capture::read_att(&bytes)?;
            if raw {
                for a in &atts {
                    println!(
                        "{:9.3}  {:?} op 0x{:02x} handle 0x{:04x}  {}",
                        a.t,
                        a.dir,
                        a.op,
                        a.handle,
                        capture::hex(&a.value, &[])
                    );
                }
            } else {
                let msgs = capture::skitch_messages(&atts);
                if msgs.is_empty() {
                    bail!(
                        "no Skitch traffic found in {} ({} ATT operations); try --raw",
                        file.display(),
                        atts.len()
                    );
                }
                print!("{}", capture::listing(&msgs, all));
            }
        }
    }
    Ok(())
}

fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// `--hoop`: `130x180`, or `100` for a square.
fn parse_hoop(v: &str) -> std::result::Result<(f64, f64), String> {
    let square = || v.parse::<f64>().ok().map(|s| format!("{s}x{s}"));
    zigzag::document::parse_hoop(v)
        .or_else(|| zigzag::document::parse_hoop(&square()?))
        .ok_or_else(|| "use WIDTHxHEIGHT in mm, e.g. 130x180, each side 10 to 1000".to_string())
}

/// `--place`: `FILE`, or `FILE@X,Y` (mm from the hoop's center).
fn parse_place(v: &str) -> std::result::Result<(PathBuf, Option<(f64, f64)>), String> {
    if let Some((file, at)) = v.rsplit_once('@')
        && let Some((x, y)) = at.split_once(',')
        && let (Ok(x), Ok(y)) = (x.trim().parse::<f64>(), y.trim().parse::<f64>())
        && x.is_finite()
        && y.is_finite()
    {
        return Ok((PathBuf::from(file), Some((x, y))));
    }
    Ok((PathBuf::from(v), None))
}

/// The production worksheet, as `-o design.html` writes it.
fn worksheet(doc: &Document, d: &Design, hoop: (f64, f64)) -> Result<String> {
    let info = zigzag::formats::worksheet::WorksheetInfo {
        title: doc.name.clone(),
        fabric: doc.settings.fabric().name.to_string(),
        hoop: Some((
            format!(
                "{} × {} mm",
                zigzag::params::fmt_num(hoop.0),
                zigzag::params::fmt_num(hoop.1)
            ),
            hoop.0,
            hoop.1,
        )),
        background: [255, 255, 255],
        names: doc.object_names(),
        spm: 400.0,
        file_threads: doc.file_threads(),
        ..Default::default()
    };
    zigzag::formats::worksheet::html(d, &info)
}

/// `convert --all`: every machine format into the folder or zip `path`.
fn write_all(doc: &Document, d: &Design, path: &Path, hoop: (f64, f64), extras: bool) -> Result<()> {
    use zigzag::formats::bundle;
    let extras = if extras {
        bundle::Extras {
            worksheet_html: Some(worksheet(doc, d, hoop)?),
            // (The design alone, not the hoop: the listing's picture.)
            preview_png: Some(preview::render_png(d, &bundle::preview_options([255, 255, 255]), bundle::PREVIEW_PX)?),
        }
    } else {
        bundle::Extras::default()
    };
    let stem = bundle::file_stem(&doc.name);
    let files = bundle::files(d, &stem, &doc.settings.export_options(), extras)?;
    let (written, kept) = bundle::write(path, &files)?;
    if bundle::is_zip(path) {
        eprintln!("wrote {} ({} files)", path.display(), files.len());
    } else {
        for p in written {
            eprintln!("wrote {}", p.display());
        }
    }
    for p in kept {
        eprintln!("kept {} as it was (not ZigZag's)", p.display());
    }
    let omitted = bundle::omitted(&bundle::formats_in(&files));
    if !omitted.is_empty() {
        eprintln!("left out {omitted}. See README.txt for format limits.");
    }
    Ok(())
}

/// `convert --sizes`: the design at each hoop's size, in one zip.
fn write_sizes(doc: &Document, hoops: &[(f64, f64)], format: Option<String>, path: &Path) -> Result<()> {
    use zigzag::document::{format_hoop, sizes};
    if let Some(f) = &format
        && zigzag::machine::profile::machine_format(f).is_none()
    {
        bail!("unknown machine format '{f}' (use pes, dst, exp, jef, vp3 or pec)");
    }
    let batch = sizes::Batch { format: format.map(|f| f.to_ascii_lowercase()), worksheet: None };
    let stop = std::sync::atomic::AtomicBool::new(false);
    let made = sizes::export_sizes(doc, &sizes::tidy_hoops(hoops), &batch, path, &stop, &|_, _| {})?;
    for o in &made {
        let hoop = format_hoop(o.hoop_mm);
        match (&o.error, &o.fit) {
            (Some(e), _) => eprintln!("{hoop}: not written: {e}"),
            (None, Some(f)) => {
                eprintln!("{hoop}: {:.0} x {:.0} mm, {} stitches", f.width_mm, f.height_mm, o.stitches);
                f.warnings.iter().for_each(|w| eprintln!("  {}", w.message()));
            }
            (None, None) => {}
        }
    }
    let written = made.iter().filter(|o| o.error.is_none()).count();
    if written == 0 {
        bail!("none of the sizes could be made");
    }
    eprintln!("wrote {} ({written} size{})", path.display(), if written == 1 { "" } else { "s" });
    Ok(())
}

fn write_output(doc: &Document, d: &Design, path: &Path, hoop: (f64, f64)) -> Result<()> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bytes = match ext.as_str() {
        "html" => worksheet(doc, d, hoop)?.into_bytes(),
        "svg" => preview::write_svg(d, &preview::PreviewOptions { hoop_mm: Some(hoop), hoop_shape: doc.settings.hoop().shape, ..Default::default() }).into_bytes(),
        "png" => preview::render_png(d, &preview::PreviewOptions { hoop_mm: Some(hoop), hoop_shape: doc.settings.hoop().shape, ..Default::default() }, 1200)?,
        other if zigzag::machine::profile::machine_format(other).is_some() => {
            zigzag::formats::write_format_with(d, other, &doc.settings.export_options())?
        }
        other => bail!("unknown output format '.{other}' (use .pes .dst .exp .jef .vp3 .pec .pen .svg .png, or .html for a worksheet)"),
    };
    zigzag::safe_write::write(path, &bytes)?;
    eprintln!("wrote {}", path.display());
    // (And what goes beside it: BERNINA's thread colors beside an EXP.)
    let (written, kept) = zigzag::formats::write_companions(d, &ext, path)?;
    for p in written {
        eprintln!("wrote {}", p.display());
    }
    for p in kept {
        eprintln!("kept {} as it was (not ZigZag's)", p.display());
    }
    Ok(())
}

/// What a design is checked by from the command line: the limits, and
/// what the limits file says of its machine.
struct JudgedBy {
    name: Option<String>,
    limits: zigzag::limits::Limits,
    shortest_stitch: Option<f64>,
    hoops: Vec<(f64, f64)>,
}

impl JudgedBy {
    /// The hoop to check in: the document's, or with a limits file's
    /// hoops, the smallest of them the design fits (the biggest, if none:
    /// it's said to be too big).
    fn hoop(&self, d: &Design, own: (f64, f64)) -> (f64, f64) {
        if self.hoops.is_empty() {
            return own;
        }
        let b = d.bounds();
        let (w, h) = (b.width() / 10.0, b.height() / 10.0);
        let mut hoops = self.hoops.clone();
        hoops.sort_by(|a, b| (a.0 * a.1).total_cmp(&(b.0 * b.1)));
        hoops
            .iter()
            .copied()
            .find(|&(hw, hh)| (w <= hw && h <= hh) || (h <= hw && w <= hh))
            .unwrap_or(*hoops.last().unwrap_or(&own))
    }
}

impl SettingsArgs {
    fn judged_by(&self, doc: &Document) -> Result<JudgedBy> {
        let file = match &self.limits {
            Some(p) => Some(
                zigzag::limits::File::parse(&std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?)
                    .map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))?,
            ),
            None => None,
        };
        let mut limits = file.as_ref().map(|f| f.check_limits()).unwrap_or_default();
        // (The design's machine's longest stitch, where the file doesn't say.)
        if file.as_ref().is_none_or(|f| f.machine.longest_stitch.is_none())
            && let Some(x) = doc
                .settings
                .machine
                .as_deref()
                .and_then(|id| zigzag::machine::profile::builtin().into_iter().find(|p| p.id == id))
                .and_then(|p| p.format)
                .and_then(zigzag::formats::longest_stitch_mm)
        {
            limits.longest_stitch = x;
        }
        if let Some(m) = self.narrow_satin {
            limits.narrowest_satin = m;
        }
        Ok(JudgedBy {
            name: file.as_ref().and_then(|f| f.name.clone()),
            limits,
            shortest_stitch: file.as_ref().and_then(|f| f.machine.shortest_stitch),
            hoops: file.map(|f| f.machine.hoops).unwrap_or_default(),
        })
    }
}

/// The hoop to check a design in: its own, with its shape, when that's the
/// size asked for; else the size asked for as a plain rectangle.
fn hoop_for(doc: &Document, own: (f64, f64)) -> zigzag::hoop::Hoop {
    let h = doc.settings.hoop();
    if (h.w - own.0).abs() < 0.005 && (h.h - own.1).abs() < 0.005 {
        h
    } else {
        zigzag::hoop::Hoop::rect(own.0, own.1)
    }
}

/// Print the checks; how many errors and warnings there were, and how
/// many notes.
fn print_checks(doc: &Document, d: &Design, hoop: zigzag::hoop::Hoop, by: &JudgedBy) -> (usize, usize) {
    let names = doc.object_names();
    let mut opt = doc.plan_options();
    opt.limits = by.limits;
    // (A machine that drops shorter stitches than the design allows.)
    if let Some(s) = by.shortest_stitch {
        opt.min_stitch = opt.min_stitch.max(s * 10.0 - 1e-6);
    }
    let (mut bad, mut infos) = (0, 0);
    for issue in checks::check(&doc.shapes, d, &opt, Some(hoop), doc.settings.cloth) {
        let level = match issue.level {
            Level::Error => "error",
            Level::Warning => "warning",
            Level::Info => "note",
        };
        if issue.level == Level::Info {
            infos += 1;
        } else {
            bad += 1;
        }
        match issue.shape {
            Some(i) => eprintln!("{level}: {}: {}", names[i], issue.message),
            None => eprintln!("{level}: {}", issue.message),
        }
    }
    (bad, infos)
}

/// `zigzag machines`'s two lines for one profile: name and hoops, then what
/// choosing it (`--machine`) changes besides the hoop (`Profile::apply`) -
/// easy to miss otherwise, since picking a machine doesn't ask for them.
fn machine_lines(p: &zigzag::machine::profile::Profile) -> String {
    let hoops: Vec<String> = p
        .hoops
        .iter()
        .map(|&h| zigzag::document::format_hoop(h))
        .collect();
    let min_stitch = p
        .min_stitch_mm
        .map(|m| format!("; min stitch {} mm", zigzag::params::fmt_num(m)))
        .unwrap_or_default();
    let lock = p
        .lock
        .map(|l| format!("; lock {}", l.format()))
        .unwrap_or_default();
    let link = p
        .link
        .and_then(|id| zigzag::machine::profile::LINKS.iter().find(|l| l.0 == id))
        .map(|l| format!("; sends over {}", l.1))
        .unwrap_or_default();
    format!(
        "{:<15} {}\n{:<15} hoops {} mm{}{}{}{}{}",
        p.id,
        p.name,
        "",
        hoops.join(", "),
        p.format
            .map(|f| format!("; reads .{f}"))
            .unwrap_or_default(),
        min_stitch,
        lock,
        link,
        if p.tested { "; sewn from ZigZag" } else { "" }
    )
}

/// What `--machine`, or a saved file, set besides the fabric, cap order and
/// overlaps (already shown next to this): easy to miss otherwise, since it
/// isn't asked for on this run of `zigzag info` or `zigzag convert`.
fn settings_note(s: &zigzag::document::Settings) -> String {
    let mut note = String::new();
    if let Some(m) = s.machine.as_deref() {
        note.push_str(&format!(", machine {m}"));
    }
    if s.min_stitch_mm != zigzag::document::DEFAULT_MIN_STITCH_MM {
        note.push_str(&format!(
            ", min stitch {} mm",
            zigzag::params::fmt_num(s.min_stitch_mm)
        ));
    }
    if s.lock != zigzag::formats::Lock::default() {
        note.push_str(&format!(", lock {}", s.lock.format()));
    }
    note
}

fn summary(d: &Design) {
    let b = d.bounds();
    eprintln!(
        "{:.1} × {:.1} mm, {} stitches, {} colors, {} trims",
        b.width() / 10.0,
        b.height() / 10.0,
        d.stitch_count(),
        d.blocks.len(),
        d.trim_count()
    );
    for (i, blk) in d.blocks.iter().enumerate() {
        let n: usize = blk.runs.iter().map(|r| r.pts.len()).sum();
        eprintln!(
            "  color {}: #{:02x}{:02x}{:02x}, {} stitches",
            i + 1,
            blk.color[0],
            blk.color[1],
            blk.color[2],
            n
        );
    }
}

fn usb(cmd: UsbCmd) -> Result<()> {
    use zigzag::machine::usb::{self, Drives};
    let drives = usb::System.list();
    match cmd {
        UsbCmd::List => {
            if drives.is_empty() {
                bail!("no USB drive plugged in");
            }
            for d in &drives {
                let free = d
                    .free
                    .map(|f| format!(", {} free", zigzag::machine::wlan::bytes(f)))
                    .unwrap_or_default();
                println!("{}  ({}{free})", d.name, d.path.display());
            }
        }
        UsbCmd::Send {
            input,
            to,
            format,
            eject,
        } => {
            let ext = input
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let stem = input
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let files: Vec<(&str, Vec<u8>)> = if ext == "svg" {
                let doc = open_design(&input)?;
                let d = doc.plan();
                let fmt = format
                    .as_deref()
                    .or_else(|| {
                        doc.settings
                            .machine
                            .as_deref()
                            .and_then(zigzag::machine::profile::builtin_named)
                            .and_then(|p| p.format)
                    })
                    .unwrap_or("pes");
                let fmt = zigzag::machine::profile::machine_format(fmt)
                    .filter(|f| *f != "pen")
                    .ok_or_else(|| anyhow::anyhow!("can't write .{fmt} (pes, dst, exp, jef, vp3, pec)"))?;
                let mut v = vec![(
                    fmt,
                    zigzag::formats::write_format_with(&d, fmt, &doc.settings.export_options())?,
                )];
                v.extend(zigzag::formats::companions(&d, fmt));
                v
            } else if let Some(fmt) = zigzag::machine::profile::machine_format(&ext) {
                vec![(fmt, std::fs::read(&input)?)]
            } else {
                bail!("send an .svg or a machine file (.pes .dst .exp .jef .vp3 .pec)");
            };
            let drive = match &to {
                Some(t) => drives
                    .iter()
                    .find(|d| d.name == *t || d.path == std::path::Path::new(t))
                    .ok_or_else(|| anyhow::anyhow!("no drive called {t}: `zigzag usb list` lists them"))?,
                None => match drives.as_slice() {
                    [one] => one,
                    [] => bail!("no USB drive plugged in"),
                    _ => bail!("more than one drive: pick one with --to (`zigzag usb list`)"),
                },
            };
            let w = usb::send(&drive.path, &stem, &files)?;
            for f in &w.files {
                println!("wrote {}", f.display());
            }
            if eject {
                usb::System.eject(&drive.path)?;
                println!("ejected {}: you can unplug it", drive.name);
            }
        }
    }
    Ok(())
}

fn wlan(cmd: WlanCmd) -> Result<()> {
    use zigzag::machine::wlan::{self, Wlan};
    let w = Wlan::real();
    let find = |w: &Wlan| {
        eprintln!("searching this network for machines…");
        w.find(&|_, _| {})
    };
    let describe = |host: &str, i: &wlan::Info| {
        let field = i
            .field_mm
            .map(|(a, b)| {
                format!(
                    ", sews {} × {} mm",
                    zigzag::params::fmt_num(a),
                    zigzag::params::fmt_num(b)
                )
            })
            .unwrap_or_default();
        format!("{host:<16} {}{field}, firmware {}", i.label(), i.firmware)
    };
    match cmd {
        WlanCmd::Find { wait } => {
            // (No longer than a day, however long is asked for.)
            let until = std::time::Instant::now() + std::time::Duration::from_secs(wait.unwrap_or(0).min(86_400));
            let mut found = find(&w);
            while found.is_empty() {
                let left = until.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() {
                    break;
                }
                std::thread::sleep(left.min(std::time::Duration::from_secs(20)));
                found = find(&w);
            }
            if found.is_empty() {
                bail!(
                    "no machine found. Is it on and awake, with Wireless LAN Enable on and joined to the same (2.4 GHz) network? \
                     You can also give its address (Settings, Wireless LAN › Others on the machine)."
                );
            }
            for f in &found {
                println!("{}", describe(&f.host, &f.info));
            }
        }
        WlanCmd::Info { host } => {
            let i = w.info(&host)?;
            println!("{}", describe(&host, &i));
            if !i.takes_designs {
                println!("takes designs: no (its transfer is off)");
            }
            if let Some(m) = i.max_bytes {
                println!("largest file: {}", wlan::bytes(m));
            }
            let m = w.memory(&host)?;
            println!(
                "Wi-Fi pocket: {} free of {}; {} design{} in it",
                wlan::bytes(m.free),
                wlan::bytes(m.total),
                m.files.len(),
                if m.files.len() == 1 { "" } else { "s" }
            );
        }
        WlanCmd::Send { input, to } => {
            let ext = input
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            // Convert first, so design errors show before the search.
            let (name, bytes, field) = if ext == "svg" {
                let doc = open_design(&input)?;
                let d = doc.plan();
                let bytes =
                    zigzag::formats::write_format_with(&d, "pes", &doc.settings.export_options())?;
                let b = d.bounds();
                let size = (b.width() / 10.0, b.height() / 10.0);
                (format!("{}.pes", doc.name), bytes, Some(size))
            } else if wlan::FORMATS.contains(&ext.as_str()) {
                let name = input
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                (name, std::fs::read(&input)?, None)
            } else {
                bail!(
                    "send an .svg, or a {} file",
                    wlan::FORMATS.map(|f| format!(".{f}")).join(", ")
                );
            };
            let host = match to {
                Some(h) => h,
                None => match find(&w).as_slice() {
                    [one] => one.host.clone(),
                    [] => bail!("no machine found on this network: give its address with --to"),
                    many => bail!(
                        "more than one machine found; pick one with --to:\n{}",
                        many.iter()
                            .map(|f| describe(&f.host, &f.info))
                            .collect::<Vec<_>>()
                            .join("\n")
                    ),
                },
            };
            let info = w.info(&host)?;
            if let (Some((dw, dh)), Some((fw, fh))) = (field, info.field_mm)
                && (dw > fw + 0.05 || dh > fh + 0.05)
            {
                bail!(
                    "the design is {} × {} mm and {} sews at most {} × {} mm",
                    zigzag::params::fmt_num(dw),
                    zigzag::params::fmt_num(dh),
                    info.label(),
                    zigzag::params::fmt_num(fw),
                    zigzag::params::fmt_num(fh)
                );
            }
            eprintln!(
                "sending {} ({}) to {}…",
                name,
                wlan::bytes(bytes.len() as u64),
                info.label()
            );
            let r = w.send(&host, &name, &bytes)?;
            match r.stored_as {
                Some(n) => println!("sent: it's in the machine's Wi-Fi pocket as {n}"),
                None => println!("sent: it's in the machine's Wi-Fi pocket"),
            }
        }
    }
    Ok(())
}

#[cfg(not(feature = "ble"))]
fn skitch(_cmd: SkitchCmd, _name: Option<String>, _scan: u64) -> Result<()> {
    bail!(
        "this build has no Bluetooth support; rebuild with `cargo build --release --features ble`"
    )
}

#[cfg(feature = "ble")]
fn skitch(cmd: SkitchCmd, name: Option<String>, scan: u64) -> Result<()> {
    use zigzag::machine::skitch::Skitch;
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async move {
        // Convert before connecting so design errors show up immediately.
        let design = match &cmd {
            SkitchCmd::Send { input, .. } => Some(zigzag::design_from_svg(input)?),
            _ => None,
        };
        eprintln!("scanning for Skitch…");
        let m = Skitch::connect(std::time::Duration::from_secs(scan), name.as_deref()).await?;
        let result = async {
            match cmd {
                SkitchCmd::Info => {
                    let i = m.info().await?;
                    let (status, err) = m.state().await?;
                    println!("model:    {}", i.model);
                    println!("serial:   {}", i.serial);
                    println!("firmware: {}", i.software_version);
                    println!(
                        "area:     {} × {} mm",
                        i.max_width as f64 / 10.0,
                        i.max_height as f64 / 10.0
                    );
                    println!("status:   {status:?} (error 0x{err:02x})");
                }
                SkitchCmd::Settings { label, log } => {
                    use zigzag::machine::capture;
                    let now = m.settings().await?;
                    let last = log
                        .as_ref()
                        .and_then(|f| std::fs::read_to_string(f).ok())
                        .and_then(|t| t.lines().last().map(str::to_string))
                        .and_then(|l| l.rsplit('\t').next().map(str::to_string))
                        .map(|h| {
                            h.split_whitespace()
                                .filter_map(|b| {
                                    u8::from_str_radix(b.trim_matches(['[', ']']), 16).ok()
                                })
                                .collect::<Vec<u8>>()
                        });
                    let marks = last
                        .as_ref()
                        .map(|l| capture::changed(l, &now))
                        .unwrap_or_default();
                    println!("{}", capture::hex(&now, &marks));
                    if !marks.is_empty() {
                        println!("changed: bytes {marks:?}");
                    }
                    if let Some(f) = log {
                        use std::io::Write;
                        let mut file = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(&f)?;
                        writeln!(file, "{label}\t{}", capture::hex(&now, &[]))?;
                    }
                }
                SkitchCmd::Status => {
                    let (status, err) = m.state().await?;
                    let p = m.progress().await?;
                    println!(
                        "status: {status:?} (error 0x{err:02x}), stitch {}, {}s",
                        p.current_stitch, p.current_time_s
                    );
                }
                SkitchCmd::Send { trace, sew, .. } => {
                    let d = design.unwrap();
                    summary(&d);
                    let info = m.info().await?;
                    let b = d.bounds();
                    if b.width() > info.max_width as f64 || b.height() > info.max_height as f64 {
                        bail!(
                            "design is {:.1} × {:.1} mm but the machine's area is {:.1} × {:.1} mm",
                            b.width() / 10.0,
                            b.height() / 10.0,
                            info.max_width as f64 / 10.0,
                            info.max_height as f64 / 10.0
                        );
                    }
                    let pen = zigzag::formats::pen::encode(&d);
                    eprintln!("uploading {} bytes…", pen.bytes.len());
                    m.upload(&pen, |f| eprint!("\r  {:3.0}%", f * 100.0))
                        .await?;
                    eprintln!("\nuploaded");
                    if trace {
                        m.mask_trace().await?;
                        eprintln!("tracing outline");
                    }
                    if sew {
                        m.start_sewing().await?;
                        eprintln!("sewing started");
                    }
                }
            }
            Ok::<_, anyhow::Error>(())
        }
        .await;
        let _ = m.disconnect().await;
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_lines_says_nothing_extra_for_a_plain_profile() {
        let p = zigzag::machine::profile::builtin_named("janome-550e").unwrap();
        let s = machine_lines(p);
        assert!(s.contains("janome-550e"));
        assert!(s.contains("hoops 200x360"));
        assert!(s.contains("; reads .jef"));
        assert!(!s.contains("min stitch"));
        assert!(!s.contains("lock"));
        assert!(!s.contains("sends over"));
        assert!(!s.contains("sewn from ZigZag"));
    }

    #[test]
    fn machine_lines_says_what_the_machine_changes() {
        // Drops stitches under 0.4 mm (see profiles.json): worth knowing
        // before `--machine melco-summit` quietly merges short stitches.
        let p = zigzag::machine::profile::builtin_named("melco-summit").unwrap();
        let s = machine_lines(p);
        assert!(s.contains("; min stitch 0.4 mm"), "{s}");
        assert!(!s.contains("; lock"), "{s}");
        assert!(!s.contains("sends over"), "{s}");
    }

    #[test]
    fn machine_lines_says_how_a_linked_machine_is_reached() {
        let p = zigzag::machine::profile::builtin_named("brother-skitch").unwrap();
        let s = machine_lines(p);
        assert!(s.contains("; sends over Bluetooth (Brother Skitch)"), "{s}");
        assert!(s.contains("; sewn from ZigZag"), "{s}");
    }

    #[test]
    fn settings_note_is_empty_for_the_usual_settings() {
        assert_eq!(settings_note(&zigzag::document::Settings::default()), "");
    }

    #[test]
    fn settings_note_names_a_non_default_min_stitch() {
        let mut s = zigzag::document::Settings::default();
        s.min_stitch_mm = 0.4;
        assert_eq!(settings_note(&s), ", min stitch 0.4 mm");
    }

    #[test]
    fn settings_note_names_the_machine_and_a_custom_lock() {
        let mut s = zigzag::document::Settings::default();
        s.machine = Some("melco-summit".into());
        s.lock = zigzag::formats::Lock::new(zigzag::formats::LockStyle::Triangle, 0.5, 6);
        let note = settings_note(&s);
        assert!(note.contains(", machine melco-summit"), "{note}");
        assert!(note.contains(", lock triangle:0.5:6"), "{note}");
    }
}
