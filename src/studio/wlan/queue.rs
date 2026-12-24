//! The saved-file source for Send to Machine. Connect serializes uploads,
//! packing designs together when firmware supports a single USB edit.
use super::*;
use crate::browse::Entry;
use zigzag::cloud::{self, designs::Item};
use zigzag::document::Document;
use zigzag::machine::{profile::Profile, wlan::SendStage};

#[derive(Default)]
pub(super) struct Progress {
    pub(super) done: Vec<Result<String, String>>,
    pub(super) active: Vec<SendStage>,
}

#[derive(Clone, Copy)]
pub(super) enum FileState<'a> {
    Waiting,
    Active(SendStage),
    Finished(&'a Result<String, String>),
}

impl Progress {
    pub(super) fn sending_label(&self, total: usize) -> String {
        let first = (self.done.len() + 1).min(total);
        let last = (self.done.len() + self.active.len()).min(total);
        let index = if last > first {
            format!("{first}–{last}")
        } else {
            first.to_string()
        };
        format!("{} {index}/{total}", tr("Sending"))
    }

    pub(super) fn state(&self, index: usize) -> FileState<'_> {
        if let Some(result) = self.done.get(index) {
            FileState::Finished(result)
        } else if let Some(&stage) = self.active.get(index - self.done.len()) {
            FileState::Active(stage)
        } else {
            FileState::Waiting
        }
    }
}

pub(super) enum Source {
    Local(Entry),
    Cloud(Item),
}

impl Source {
    pub(super) fn name(&self) -> &str {
        match self {
            Self::Local(file) => &file.name,
            Self::Cloud(item) => &item.name,
        }
    }

    fn stem(&self) -> String {
        match self {
            Self::Local(file) => file.path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            Self::Cloud(item) => item.name.strip_suffix(".svg").unwrap_or(&item.name).to_owned(),
        }
    }
}

/// Saved designs temporarily replace the open document at the top of
/// Send to Machine. Keep the selection in its original display order.
#[derive(Default)]
pub(super) struct Queue {
    pub(super) files: Arc<[Source]>,
    /// The fallback for a document that cannot send saved files. Dropped
    /// with the queue, without changing the document or machine defaults.
    pub(super) machine: Option<String>,
    pub(super) progress: Arc<Mutex<Progress>>,
    /// First visible row requested by the sender. None after manual scrolling.
    pub(super) follow: Option<usize>,
    pub(super) stop: SendStop,
    pub(super) error: Option<String>,
}

impl Queue {
    pub(super) fn all_sent(&self) -> bool {
        let p = self.progress.lock().unwrap();
        p.done.len() == self.files.len() && p.done.iter().all(Result::is_ok)
    }
}

// One catalog per queue, even for serial transfers. The content GET
// independently checks the selected version to close the download race.
struct CloudSource {
    api: cloud::Api,
    items: std::collections::HashMap<String, Item>,
}

impl CloudSource {
    fn load(api: cloud::Api) -> Result<Self, String> {
        let list = api
            .call("GET", "/v1/assets", None, &[])
            .map_err(|e| e.say())?;
        let items = cloud::designs::parse_list(&list)
            .into_iter()
            .map(|item| (item.id.clone(), item))
            .collect();
        Ok(Self { api, items })
    }
}

struct Transfer {
    login: Option<connect::Login>,
    dest: Dest,
    label: String,
    format: &'static str,
    /// The app's machine: a saved design is sewn by its rules, as it
    /// would be opened and sent.
    profile: Profile,
    limits: zigzag::limits::Limits,
    field: Option<(f64, f64)>,
    device: Option<String>,
    wire: Wlan,
    drives: Arc<dyn Drives>,
}

impl Transfer {
    /// `planned`: before the stitches are rounded to whole 0.1 mm steps,
    /// when half a step over the field may still come to an exact fit.
    fn check_size(&self, b: zigzag::geom::Bounds, planned: bool) -> anyhow::Result<()> {
        anyhow::ensure!(!b.is_empty(), "{}", tr("There's nothing to sew yet."));
        // SVG transforms can leave a few millionths of a mm on an exact
        // fit. Allow 0.0001 mm, well below a single machine step (0.1 mm).
        const EPS: f64 = 0.001;
        let fits = |w: f64, h: f64, over: f64| {
            b.width() <= w * 10. + over && b.height() <= h * 10. + over
        };
        if let Some((w, h)) = self.field {
            anyhow::ensure!(
                fits(w, h, if planned { 0.5 } else { EPS }),
                "{}",
                tr!(
                    "Too big for this machine: it sews up to {size}.",
                    size = crate::units::fmt_size(w * 10., h * 10.)
                )
            );
        }
        // Any hoop of the machine's will do. The one the open design is in
        // says nothing about a saved file.
        anyhow::ensure!(
            self.profile.hoops.iter()
                .any(|&(w, h)| fits(w, h, EPS))
                || self.profile.shaped_hoops.iter().any(|h| h.fits_size(b.width() / 10., b.height() / 10., false)),
            "{}",
            tr("Too big for the hoop.")
        );
        Ok(())
    }

    fn prepare(&self, stem: &str, path: &std::path::Path) -> anyhow::Result<usb::DesignFiles> {
        let (doc, original) = {
            use zigzag::formats::{READABLE_FORMATS, read};
            let ext = path
                .extension()
                .and_then(|v| v.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            anyhow::ensure!(
                ext == "svg" || READABLE_FORMATS.contains(&ext.as_str()),
                "Unsupported file"
            );
            let meta = path.metadata()?;
            anyhow::ensure!(
                meta.is_file() && meta.len() <= 64 << 20,
                "Invalid or oversized file"
            );
            if ext != "svg" {
                let bytes = std::fs::read(path)?;
                let file = read::read_stitch_file_at(&bytes, path)?;
                // (Other notes, such as a thread count that's off in its
                // header, leave the stitches whole.)
                anyhow::ensure!(!file.incomplete, "{}", file.notes.join(", "));
                // Validate actual needle coordinates before any conversion
                // can merge short stitches at the edges.
                let mut bounds = zigzag::geom::Bounds::empty();
                for &point in file.blocks.iter().flat_map(|b| &b.runs).flatten() {
                    bounds.add(point);
                }
                self.check_size(bounds, false)?;
                let mut doc = Document::from_svg(&read::import_svg(&file, &ext, None), stem, None)?;
                doc.settings.min_stitch_mm = *zigzag::document::MIN_STITCH_MM.start();
                (doc, (ext == self.format).then_some(bytes))
            } else {
                (Document::open(path)?, None)
            }
        };
        self.export(stem, doc, original)
    }

    // Keep the cloud version separate from any local edits or linked copy.
    // Only the worker reads it, one design at a time.
    fn prepare_cloud(
        &self,
        stem: &str,
        item: &Item,
        source: &CloudSource,
    ) -> anyhow::Result<usb::DesignFiles> {
        let changed = || anyhow::anyhow!("{}", tr("The file list changed. Refresh and try again."));
        let current = source.items.get(&item.id).ok_or_else(changed)?;
        let tag = item.etag.as_deref().ok_or_else(changed)?;
        if current.etag != item.etag || current.name != item.name {
            return Err(changed());
        }
        let path = format!("/v1/assets/{}", cloud::encode(&item.id));
        let bytes = source
            .api
            .fetch_version(&path, tag)
            .map_err(|e| match e.status {
                404 | 412 => changed(),
                _ => anyhow::anyhow!(e.say()),
            })?;
        anyhow::ensure!(bytes.len() <= 64 << 20, "Invalid or oversized file");
        let doc = Document::from_svg(std::str::from_utf8(&bytes)?, stem, None)?;
        self.export(stem, doc, None)
    }

    fn export(&self, stem: &str, mut doc: Document, original: Option<Vec<u8>>) -> anyhow::Result<usb::DesignFiles> {
        // As opening it does (see `Studio::follow_app_machine`).
        self.profile.apply(&mut doc.settings, true);
        let options = zigzag::design::PlanOptions { limits: self.limits, ..doc.plan_options() };
        let design = zigzag::design::plan(stem, &doc.shapes, &options);
        let b = design.bounds();
        anyhow::ensure!(
            !b.is_empty() && design.stitch_count() > 0,
            "{}",
            tr("There's nothing to sew yet.")
        );
        self.check_size(b, true)?;
        let bytes = match original {
            Some(bytes) => bytes,
            None => zigzag::formats::write_format_checked(
                &design,
                self.format,
                &doc.settings.export_options(),
                |cmds| self.check_size(super::sewn_bounds(cmds), false),
            )?,
        };
        let mut files = vec![(self.format, bytes)];
        if matches!(self.dest, Dest::Drive(_) | Dest::Stick(_)) {
            files.extend(zigzag::formats::companions(&design, self.format));
        }
        Ok(files)
    }

    fn prepare_source(
        &self,
        entry: &Source,
        cloud: Option<&Result<CloudSource, String>>,
    ) -> Result<(String, usb::DesignFiles), String> {
        let stem = entry.stem();
        let files = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match entry {
            Source::Local(file) => self.prepare(&stem, &file.path),
            Source::Cloud(item) => match cloud {
                Some(Ok(api)) => self.prepare_cloud(&stem, item, api),
                Some(Err(e)) => Err(anyhow::anyhow!("{e}")),
                None => Err(anyhow::anyhow!("{}", tr("Sign In"))),
            },
        }))
        .map_err(|_| tr("Can't be read").to_owned())?
        .map_err(|e| format!("{e:#}"))?;
        Ok((stem, files))
    }

    fn send_group(
        &self,
        group: &[Source],
        cloud: Option<&Result<CloudSource, String>>,
        stop: &SendStop,
        progress: impl Fn(usize, SendStage),
    ) -> Vec<Result<String, String>> {
        let mut results = vec![Err(tr("Stopped").to_owned()); group.len()];
        let mut ready = Vec::new();
        let mut slots = Vec::new();
        for (i, entry) in group.iter().enumerate() {
            if stop.requested() {
                return results;
            }
            match self.prepare_source(entry, cloud) {
                Ok(file) => {
                    ready.push(file);
                    slots.push(i);
                }
                Err(e) => results[i] = Err(e),
            }
        }
        if ready.is_empty() || stop.requested() {
            return results;
        }
        match &self.dest {
            Dest::Drive(path) => {
                // Re-identify the drive before every group, even if the mount
                // point is still present after an unplug/replug.
                let drive =
                    self.drives.list().into_iter().find(|d| {
                        d.path == *path && d.is_machine() && self.device.as_ref() == Some(&d.device)
                    });
                let Some(drive) = drive else {
                    for i in slots {
                        results[i] = Err(tr("Not found").into());
                    }
                    return results;
                };
                if stop.requested() {
                    return results;
                }
                for &i in &slots {
                    progress(i, SendStage::Sending);
                }
                for (i, sent) in slots.into_iter().zip(drive.send_group(&ready, stop)) {
                    results[i] = sent
                        .map(|w| {
                            w.files[0]
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        })
                        .map_err(|e| format!("{e:#}"));
                }
            }
            Dest::Stick(_) => unreachable!("Connect uses single-file receipts"),
            Dest::Wifi(host) => {
                // The Wi-Fi protocol accepts a single design per request.
                // Finish its receipt before the next upload starts.
                for (i, (stem, files)) in slots.into_iter().zip(ready) {
                    if stop.requested() {
                        break;
                    }
                    let name = format!("{}.{}", usb::machine_name(&stem), self.format);
                    results[i] = self
                        .wire
                        .send_with_progress(host, &name, &files[0].1, stop, |stage| progress(i, stage))
                        .map(|r| r.stored_as.unwrap_or(name))
                        .map_err(|e| format!("{e:#}"));
                }
            }
        }
        results
    }
}

impl Studio {
    pub(crate) fn browse_send_override(&self) -> Option<&str> {
        self.wlan.queue.as_ref()?.machine.as_deref()
    }

    pub(crate) fn browse_send_open(&self) -> bool {
        self.wlan.queue.is_some()
    }

    pub(crate) fn open_file_send(&mut self, files: Vec<Entry>) {
        self.open_send_sources(files.into_iter().map(Source::Local).collect());
    }

    pub(crate) fn open_cloud_send(&mut self, items: Vec<Item>) {
        self.open_send_sources(items.into_iter().map(Source::Cloud).collect());
    }

    fn open_send_sources(&mut self, files: Vec<Source>) {
        if files.is_empty() || self.browse_send_open() {
            return;
        }
        let Some(id) = self.browse_send_machine() else { return };
        let machine = (self.send_profile().map(|p| p.id.as_str()) != Some(id)).then(|| id.to_owned());
        self.wlan.queue = Some(Queue {
            machine,
            files: files.into(),
            follow: Some(usize::MAX),
            ..Default::default()
        });
        self.wlan.page = Page::Main;
        self.wlan.open = true;
        self.find_send_devices(false);
    }

    pub(crate) fn close_file_send(&mut self) {
        if let Some(q) = self.wlan.queue.take() {
            q.stop.request();
            self.wlan.open = false;
        }
    }

    pub(super) fn start_queue(&mut self, ctx: &egui::Context, dest: Dest) -> Result<(), String> {
        if crate::teach::rehearse::stops_at("a design sent to a machine") || self.teach.acting() {
            return Err(tr("Cancel").into());
        }
        let snap = self.wlan.snapshot();
        let missing = || tr("Not found").to_owned();
        let mut login = None;
        let (format, field, device, label, batch_size) = match &dest {
            Dest::Drive(path) => {
                let d = snap.drive(path).filter(|d| d.is_machine()).ok_or_else(missing)?;
                (
                    self.usb_format().ok_or_else(missing)?,
                    None,
                    Some(d.device.clone()),
                    d.name.clone(),
                    d.batch_size(),
                )
            }
            Dest::Stick(id) => {
                let (account, label, ext) = self.connect_target(id)?;
                login = Some(account);
                (ext, None, None, label, 1)
            }
            Dest::Wifi(host) if self.sends_wifi() => {
                let m = snap.machine(host).ok_or_else(missing)?;
                (
                    format_for(self.send_profile().and_then(|p| p.format)),
                    m.info.field_mm,
                    None,
                    m.info.label(),
                    1,
                )
            }
            _ => return Err(missing()),
        };
        let mut batch = match &dest {
            Dest::Stick(id) => Some(self.connect_batch(&snap, id)),
            _ => None,
        };
        let only_check = batch.as_ref().is_some_and(|b| b.checking());
        let transfer = Transfer {
            login,
            dest,
            label,
            format,
            field,
            device,
            profile: self.send_profile().cloned().ok_or_else(missing)?,
            limits: self.ed.limits,
            wire: self.wlan.link(),
            drives: self.wlan.drives(),
        };
        let from_cloud = self.wlan.queue.as_ref().is_some_and(|q| matches!(q.files.first(), Some(Source::Cloud(_))));
        let account = if from_cloud && !only_check {
            let base = self.library.base.clone().or_else(crate::share::server).ok_or_else(crate::share::no_server)?;
            let device = self.account.signed_in().ok_or_else(|| tr("Sign In").to_owned())?.device;
            Some((base, device))
        } else {
            None
        };
        let queue = self.wlan.queue.as_mut().ok_or_else(missing)?;
        let jobs = queue.files.clone();
        let shared = self.wlan.shared.clone();
        let stop = {
            let mut snap = shared.lock().unwrap();
            let stop = snap.begin_send(jobs[0].name().to_owned(), true)?;
            if let Dest::Stick(id) = &transfer.dest {
                snap.sending_stick = Some(id.clone());
            }
            snap.checking_receipt = only_check;
            stop
        };
        let progress = Arc::new(Mutex::new(Progress::default()));
        queue.stop = stop.clone();
        queue.progress = progress.clone();
        queue.error = None;
        let ctx = ctx.clone();
        let worker = std::thread::Builder::new()
            .name("design-queue".into())
            .spawn(move || {
                let mut last = None;
                let cloud = account.map(|(base, device)| cloud::account::session(&base, &device).and_then(CloudSource::load));
                let mut session = match &transfer.dest {
                    Dest::Stick(id) => Some(connect::SendSession::new(
                        transfer.login.as_ref().expect("authenticated stick"), id,
                    )),
                    _ => None,
                };
                std::thread::scope(|scope| {
                    let mut next: Option<std::thread::ScopedJoinHandle<'_, _>> = None;
                    // Packing can inspect one item beyond the accepted prefix.
                    // Reuse that download or its error on the next iteration.
                    let mut deferred = None;
                    let mut skip_to = 0;
                    for (index, group) in jobs.chunks(batch_size).enumerate() {
                        if index < skip_to { continue; }
                        // Preserve earlier receipts
                        // in place, even when successes and failures were interleaved.
                        if let Some(prior) = batch.as_ref().and_then(|b| b.previous(index, only_check)) {
                            progress.lock().unwrap().done.push(prior);
                            continue;
                        }
                        if stop.requested() {
                            progress
                                .lock()
                                .unwrap()
                                .done
                                .resize(jobs.len(), Err(tr("Stopped").into()));
                            break;
                        }
                        progress.lock().unwrap().active = vec![SendStage::Checking; group.len()];
                        shared.lock().unwrap().sending = Some(if group.len() == 1 {
                            group[0].name().to_owned()
                        } else {
                            trn!("{n} design", "{n} designs", n = group.len())
                        });
                        ctx.request_repaint();
                        let sent = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            let update = |i: usize, stage| {
                                progress.lock().unwrap().active[i] = stage;
                                ctx.request_repaint();
                            };
                            let (Dest::Stick(id), Some(batch), Some(session)) =
                                (&transfer.dest, &mut batch, &mut session)
                            else {
                                return transfer.send_group(group, cloud.as_ref(), &stop, update);
                            };
                            if only_check {
                                return vec![batch.entry(index).send_in(
                                    session, "", transfer.format, &[], &stop, || {},
                                )];
                            }
                            let entry = &group[0];
                            let prepared = match deferred.take() {
                                Some((i, result)) if i == index => result,
                                _ => match next.take() {
                                    Some(handle) => handle.join().unwrap_or_else(|_| Err(tr("Can't be read").into())),
                                    None => transfer.prepare_source(entry, cloud.as_ref()),
                                }
                            };
                            let (stem, mut files) = match prepared {
                                Ok(file) => file,
                                Err(e) => {
                                    batch.preparation_failed(index, entry.name(), &e);
                                    return vec![Err(e)];
                                }
                            };
                            if stop.requested() {
                                return vec![Err(tr("Stopped").into())];
                            }
                            let upcoming = (index + 1..jobs.len())
                                .find(|&i| batch.previous(i, false).is_none());
                            let bind = |report: &mut connect::Report, source: &Source| match source {
                                Source::Local(file) => report.bind(id, format, Some(&file.path), 0),
                                Source::Cloud(item) => report.bind_cloud(id, format, &item.id),
                            };
                            // (A design with a file beside it goes by itself:
                            // that file's name follows from the design's.)
                            if upcoming == Some(index + 1) && files.len() == 1 && session.supports_batch(&stop)
                                && let Some(results) = batch.try_pack(
                                    session, index, format, &stop,
                                    |i, report, remaining| {
                                        let source = jobs.get(i)?;
                                        bind(report, source);
                                        if i == index {
                                            return (files[0].1.len() <= remaining)
                                                .then(|| (stem.clone(), files[0].1.clone()));
                                        }
                                        match transfer.prepare_source(source, cloud.as_ref()) {
                                            Ok((name, mut parts)) if parts[0].1.len() <= remaining => {
                                                Some((name, parts.pop()?.1))
                                            }
                                            result => {
                                                deferred = Some((i, result));
                                                None
                                            }
                                        }
                                    },
                                    |count, confirming| {
                                        let stage = if confirming { SendStage::Confirming } else { SendStage::Sending };
                                        progress.lock().unwrap().active = vec![stage; count];
                                        ctx.request_repaint();
                                    },
                                )
                            {
                                return results;
                            }
                            let report = batch.entry(index);
                            bind(report, entry);
                            report.beside(files.split_off(1));
                            update(0, SendStage::Sending);
                            vec![report.send_in(session, &stem, format, &files[0].1, &stop, || {
                                update(0, SendStage::Confirming);
                                // Download and convert at most one design while the stick
                                // saves this one. Only this queue thread may upload.
                                if let Some(i) = upcoming && deferred.is_none() && !stop.requested() {
                                    let (transfer, source, api) = (&transfer, &jobs[i], cloud.as_ref());
                                    next = std::thread::Builder::new()
                                        .name("prepare-design".into())
                                        .spawn_scoped(scope, move || transfer.prepare_source(source, api))
                                        .ok();
                                }
                            })]
                        }))
                        .unwrap_or_else(|_| vec![Err(tr("Not found").to_owned()); group.len()]);
                        if sent.len() > group.len() {
                            skip_to = index + sent.len();
                        }
                        for (entry, result) in jobs[index * batch_size..].iter().zip(&sent) {
                            // Keep a successful USB receipt available for Eject
                            // even if a subsequent design did not fit.
                            if result.is_ok() || last.is_none() {
                                let stem = entry.stem();
                                last = Some(Sent {
                                    finished: Instant::now(),
                                    to: transfer.dest.clone(),
                                    label: transfer.label.clone(),
                                    name: format!("{}.{}", usb::machine_name(&stem), format),
                                    result: result.clone().map(Some),
                                });
                            }
                        }
                        {
                            let mut p = progress.lock().unwrap();
                            p.active.clear();
                            let count = sent.len();
                            p.done.extend(sent);
                            // A timed-out upload can still own the stick. Leave the
                            // remaining designs for an explicit retry after checking.
                            if !only_check && batch.as_ref().is_some_and(|b| b.waiting_for_stick(index, count)) {
                                p.done.resize(jobs.len(), Err(tr("Stopped").into()));
                                break;
                            }
                        }
                        ctx.request_repaint();
                    }
                });
                let mut s = shared.lock().unwrap();
                s.sent = last;
                s.connect_batch = batch.map(Arc::new);
                s.sending = None;
                s.sending_stick = None;
                ctx.request_repaint();
            });
        if let Err(e) = worker {
            let mut s = self.wlan.shared.lock().unwrap();
            s.sending = None;
            s.sending_stick = None;
            return Err(e.to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn results(s: &Studio) -> Vec<Result<String, String>> {
        s.wlan
            .queue
            .as_ref()
            .unwrap()
            .progress
            .lock()
            .unwrap()
            .done
            .clone()
    }

    fn files(paths: Vec<PathBuf>) -> Vec<Entry> {
        paths
            .into_iter()
            .map(|path| Entry {
                name: path.file_name().unwrap().to_string_lossy().into_owned(),
                ext: path.extension().unwrap().to_string_lossy().into_owned(),
                path,
                size: 0,
                modified: 0,
                preview_stamp: 0,
                missing: false,
                folder: false,
            })
            .collect()
    }

    #[test]
    fn saved_files_follow_the_machines_rules_and_any_of_its_hoops() {
        use zigzag::formats::{LockStyle, read::read_stitch_file, write_format};
        let dir = std::env::temp_dir().join(format!("zz-rules-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Studio::with_file(None, None);
        s.choose_machine(Some("brother-innov-is-nv880e"));
        s.ed.doc.settings.hoop = (100., 100.);
        let mut profile = s.send_profile().unwrap().clone();
        let transfer = |profile: &Profile| Transfer {
            login: None,
            dest: Dest::Wifi("x".into()),
            label: "x".into(),
            format: "pes",
            profile: profile.clone(),
            limits: s.ed.limits,
            field: None,
            device: None,
            wire: Wlan::new(Arc::new(SimMachine::new("x"))),
            drives: Arc::new(SimDrives::new()),
        };
        // 130 mm across: past the open design's hoop, inside the machine's.
        let svg = dir.join("two.svg");
        std::fs::write(&svg, r#"<svg xmlns="http://www.w3.org/2000/svg" width="140mm" height="30mm" viewBox="0 0 140 30"><rect id="a_fill" width="20" height="20" fill="red"/><rect id="b_fill" x="110" width="20" height="20" fill="blue"/></svg>"#).unwrap();
        let points = |b: &[u8]| {
            let f = read_stitch_file(b, "pes").unwrap();
            f.blocks.iter().flat_map(|b| &b.runs).map(Vec::len).sum::<usize>()
        };
        let mut sizes = Vec::new();
        for (style, min) in [(LockStyle::Back, None), (LockStyle::None, None), (LockStyle::Back, Some(1.0))] {
            profile.lock = Some(zigzag::formats::Lock::new(style, 0.4, 4));
            profile.min_stitch_mm = min;
            let sent = transfer(&profile).prepare("two", &svg).unwrap().remove(0).1;
            let mut opened = Document::open(&svg).unwrap();
            profile.apply(&mut opened.settings, true);
            let design = opened.plan();
            let options = opened.settings.export_options();
            let expected = zigzag::formats::write_format_with(&design, "pes", &options).unwrap();
            assert_eq!(points(&sent), points(&expected), "{style:?} {min:?}");
            sizes.push(points(&sent));
        }
        assert!(sizes[1] < sizes[0] && sizes[2] != sizes[0], "{sizes:?}");
        // A note about the header doesn't stop it, missing stitches do.
        let whole = write_format(&Document::open(&svg).unwrap().plan(), "dst").unwrap();
        let cut = dir.join("cut.dst");
        std::fs::write(&cut, &whole[..whole.len() - 60]).unwrap();
        assert!(read_stitch_file(&std::fs::read(&cut).unwrap(), "dst").unwrap().incomplete);
        assert!(transfer(&profile).prepare("cut", &cut).is_err());
        std::fs::write(&cut, whole).unwrap();
        assert!(transfer(&profile).prepare("cut", &cut).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn queue_sends_multiple_pes_designs_over_wifi() {
        let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/badge.svg");
        let mut s = Studio::with_file(Some(file.clone()), None);
        let sim = SimMachine::new(SIM_HOST);
        s.wlan.sim = Some(sim.clone());
        s.choose_machine(Some("brother-innov-is-nv880e"));
        let ctx = egui::Context::default();
        s.wlan.search(&ctx);
        for _ in 0..500 {
            if s.wlan.snapshot().live().next().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        s.wlan.chosen = Some(SIM_HOST.into());
        let other = file.with_file_name("groups.svg");
        s.open_file_send(files(vec![file, other]));
        s.start_queue(&ctx, Dest::Wifi(SIM_HOST.into())).unwrap();
        for _ in 0..500 {
            if s.wlan.snapshot().sending.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let got = sim.received();
        assert_eq!(got.len(), 2, "{:?}", results(&s));
        assert!(got.iter().all(|b| b.starts_with(b"#PES")));
        assert!(s.wlan.queue.as_ref().unwrap().all_sent());
    }

    #[test]
    fn queue_validates_each_design_and_retains_success_for_eject() {
        let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/badge.svg");
        let mut s = Studio::with_file(Some(file.clone()), None);
        s.choose_machine(Some("brother-4x4"));
        let dir = std::env::temp_dir().join(format!("zz-multiple-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let drives = SimDrives::new();
        drives.plug(&dir, "Test", "Brother PR-670E");
        s.wlan.sim_drives = Some(drives);
        s.wlan.list_drives_now();
        s.wlan.drive = Some(dir.clone());
        let too_wide = dir.join("wide.svg");
        std::fs::write(&too_wide, r#"<svg xmlns="http://www.w3.org/2000/svg" width="260mm" height="10mm" viewBox="0 0 260 10"><path d="M1 1L259 9" stroke="red" fill="none"/></svg>"#).unwrap();
        let second = dir.join("badge.svg");
        std::fs::copy(&file, &second).unwrap();
        s.open_file_send(files(vec![file, too_wide, second, dir.join("missing.pes")]));
        s.start_queue(&egui::Context::default(), Dest::Drive(dir.clone()))
            .unwrap();
        for _ in 0..500 {
            if s.wlan.snapshot().sending.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let r = results(&s);
        assert_eq!(r.len(), 4, "{r:?}");
        assert!(r[0].is_ok() && r[2].is_ok() && r[3].is_err(), "{r:?}");
        assert_eq!(r[1].as_deref().unwrap_err(), tr("Too big for the hoop."));
        assert_ne!(r[0], r[2]);
        assert!(!s.wlan.queue.as_ref().unwrap().all_sent());
        assert!(s.wlan.snapshot().sent.unwrap().result.is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod review_0123 {
    use super::*;
    use zigzag::formats::{Lock, LockStyle};

    // Only prepare the bytes. Neither a real drive nor a network is involved.
    fn transfer(style: LockStyle) -> Transfer {
        let mut profile = zigzag::machine::profile::builtin_named("brother-4x4-wlan")
            .unwrap()
            .clone();
        profile.lock = Some(Lock::new(style, 0.4, 3));
        Transfer {
            login: None,
            dest: Dest::Wifi("sim".into()),
            label: "sim".into(),
            format: "pes",
            profile,
            field: Some((100., 100.)),
            limits: Default::default(),
            device: None,
            wire: Wlan::new(Arc::new(SimMachine::new("sim"))),
            drives: Arc::new(SimDrives::new()),
        }
    }

    fn prepare(t: &Transfer, file: &str, data: &[u8]) -> anyhow::Result<Vec<u8>> {
        let path =
            std::env::temp_dir().join(format!("zigzag-review-{}-{file}", std::process::id()));
        std::fs::File::create_new(&path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, data))
            .unwrap();
        let result = t.prepare("design", &path);
        std::fs::remove_file(path).unwrap();
        Ok(result?.remove(0).1)
    }

    fn edge(height: f64) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
            <path id="edge_manual" fill="none" stroke="red" stroke-width="0.3" d="M10 {height} H20 V0 H30"/>
        </svg>"#
        )
    }

    #[test]
    fn final_stitches_including_ties_must_fit_the_field_and_hoop() {
        let mut t = transfer(LockStyle::Triangle);
        prepare(&t, "small.svg", edge(80.).as_bytes()).unwrap();
        for format in ["pes", "pec", "dst", "exp", "jef", "vp3"] {
            t.format = format;
            t.field = Some((100., 100.));
            t.profile.hoops = vec![(120., 120.)];
            assert!(prepare(&t, "ties.svg", edge(99.9).as_bytes()).is_err(), "{format}");
            t.field = None;
            prepare(&t, "room.svg", edge(99.9).as_bytes()).unwrap();
            t.profile.hoops = vec![(100., 100.)];
            assert!(prepare(&t, "tight.svg", edge(99.9).as_bytes()).is_err(), "{format}");
        }
    }

    #[test]
    fn exact_fit_survives_svg_roundoff() {
        let t = transfer(LockStyle::None);
        assert!(prepare(&t, "too-large.svg", edge(100.1).as_bytes()).is_err());
        prepare(&t, "exact.svg", edge(100.).as_bytes()).unwrap();
    }

    /// Under half a step over the field, rounded to an exact fit, is sent
    /// (the hoop has room: it's the field that's exact).
    #[test]
    fn a_plan_that_rounds_to_the_field_is_sent() {
        let mut t = transfer(LockStyle::None);
        t.profile.hoops = vec![(120., 120.)];
        for height in [100.02, 100.04] {
            let bytes = prepare(&t, "rounds.svg", edge(height).as_bytes()).unwrap();
            let file = zigzag::formats::read::read_stitch_file(&bytes, "pes").unwrap();
            let mut b = zigzag::geom::Bounds::empty();
            for &p in file.blocks.iter().flat_map(|b| &b.runs).flatten() {
                b.add(p);
            }
            assert_eq!(b.height(), 1000.0, "{height}");
        }
    }

    #[test]
    fn matching_format_preserves_original() {
        let no = transfer(LockStyle::None);
        let yes = transfer(LockStyle::Back);
        let input = prepare(&no, "without.svg", edge(80.).as_bytes()).unwrap();
        let other = prepare(&yes, "with.svg", edge(80.).as_bytes()).unwrap();
        let out = prepare(&yes, "same.pes", &input).unwrap();
        let points = |b: &[u8]| {
            zigzag::formats::read::read_stitch_file(b, "pes")
                .unwrap()
                .blocks
                .iter()
                .flat_map(|b| &b.runs)
                .map(Vec::len)
                .sum::<usize>()
        };
        assert!(points(&other) > points(&input));
        assert_eq!(out, input);
    }

    #[test]
    fn usb_respects_the_configured_hoops_without_a_reported_field() {
        let mut t = transfer(LockStyle::None);
        t.field = None;
        t.dest = Dest::Drive("sim".into());
        assert!(prepare(&t, "large.svg", edge(110.).as_bytes()).is_err());
        t.profile.hoops.push((120., 120.));
        prepare(&t, "large.svg", edge(110.).as_bytes()).unwrap();
    }

    #[test]
    fn exp_must_end_on_a_record_boundary() {
        let t = transfer(LockStyle::None);
        let valid = [10, 10, 10, 10];
        prepare(&t, "whole.exp", &valid).unwrap();
        let mut accepted = Vec::new();
        for tail in [&[10][..], &[0x80, 4], &[0x80, 4, 2]] {
            if prepare(&t, "cut.exp", &[&valid[..], tail].concat()).is_ok() {
                accepted.push(tail);
            }
        }
        assert!(
            accepted.is_empty(),
            "accepted incomplete tails {accepted:?}"
        );
    }

    #[test]
    fn cloud_version_changed_during_download() {
        use serde_json::json;
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let api = cloud::Api::new(&format!("http://{}", server.server_addr().to_ip().unwrap()));
        let list = json!({"assets":[{"id":"item","kind":"design","format":"svg","etag":"v1","name":"Badge"}]});
        let old = cloud::designs::parse_list(&list).remove(0);
        let worker = std::thread::spawn(move || {
            let req = server
                .recv_timeout(Duration::from_secs(4))
                .unwrap()
                .unwrap();
            assert_eq!(req.url(), "/v1/assets");
            req.respond(tiny_http::Response::from_string(list.to_string()))
                .unwrap();
            let req = server
                .recv_timeout(Duration::from_secs(4))
                .unwrap()
                .unwrap();
            assert_eq!(req.url(), "/v1/assets/item");
            if req
                .headers()
                .iter()
                .any(|h| h.field.equiv("If-Match") && h.value.as_str() == "\"v1\"")
            {
                req.respond(tiny_http::Response::empty(412)).unwrap();
            } else {
                let changed = tiny_http::Response::from_string(edge(70.))
                    .with_header(tiny_http::Header::from_bytes(&b"ETag"[..], &b"v2"[..]).unwrap());
                req.respond(changed).unwrap();
            }
        });
        let t = transfer(LockStyle::None);
        let source = CloudSource::load(api).unwrap();
        let out = t.prepare_cloud("Badge", &old, &source);
        worker.join().unwrap();
        assert!(
            out.is_err(),
            "prepared {:?} PES bytes for v2 even though v1 selected",
            out.ok().map(|f| f[0].1.len())
        );
    }
}
