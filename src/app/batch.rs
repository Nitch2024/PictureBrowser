
use super::*;
use crate::imgedit::{self, Action, Adjust, ResizeSpec};
use image::RgbaImage;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

pub(super) const FORMATS: [(&str, &str); 8] = [("Keep original format", ""), ("JPEG", "jpg"), ("PNG", "png"), ("BMP", "bmp"), ("TIFF", "tif"), ("WebP (lossless)", "webp"), ("Targa", "tga"), ("GIF", "gif")];
const EXISTS: [&str; 3] = ["Rename", "Overwrite", "Skip"];
const ADDABLE: [&str; 8] = ["Rotate 90° left", "Rotate 90° right", "Rotate 180°", "Flip horizontal", "Flip vertical", "Crop", "Resize", "Adjust"];
const PREVIEW_SIDE: u32 = 360;

pub(super) struct BatchState {
    paths: Vec<PathBuf>,
    tab: usize,
    actions: Vec<Action>,
    chosen: Option<usize>,
    add: usize,
    use_input_folder: bool,
    folder: String,
    pattern: String,
    format: usize,
    quality: u8,
    exists: usize,
    keep_date: bool,
    base: Option<(RgbaImage, f32)>,
    before: Option<TextureHandle>,
    after: Option<TextureHandle>,
    after_for: Option<Vec<Action>>,
    sizes: ((u32, u32), (u32, u32)),
}

pub(super) struct RunState {
    total: usize,
    done: usize,
    failed: Vec<String>,
    last: Option<PathBuf>,
    rx: Receiver<Option<(PathBuf, Result<Option<PathBuf>, String>)>>,
    cancel: Arc<AtomicBool>,
    finished: bool,
}

impl BatchState {
    pub(super) fn new(paths: Vec<PathBuf>) -> BatchState {
        let folder = paths.first().and_then(|p| p.parent()).map(|p| p.display().to_string()).unwrap_or_default();
        BatchState {
            paths,
            tab: 0,
            actions: Vec::new(),
            chosen: None,
            add: 6,
            use_input_folder: true,
            folder,
            pattern: "{Filename}".into(),
            format: 1,
            quality: 90,
            exists: 0,
            keep_date: false,
            base: None,
            before: None,
            after: None,
            after_for: None,
            sizes: ((0, 0), (0, 0)),
        }
    }
}

fn new_action(k: usize) -> Action {
    match k {
        0 => Action::RotateLeft,
        1 => Action::RotateRight,
        2 => Action::Rotate180,
        3 => Action::FlipHorizontal,
        4 => Action::FlipVertical,
        5 => Action::Crop { x: 0, y: 0, w: 640, h: 480 },
        6 => Action::Resize(ResizeSpec::default()),
        _ => Action::Adjust(Adjust::default()),
    }
}

impl App {
    pub(super) fn open_batch(&mut self, paths: Vec<PathBuf>) {
        self.dialog = Dialog::Batch(Box::new(BatchState::new(paths)));
    }

    pub(super) fn batch_dialogs(&mut self, ctx: &egui::Context) -> bool {
        match &mut self.dialog {
            Dialog::Batch(state) => {
                match batch_window(ctx, state) {
                    Some(true) => {
                        let run = start(state);
                        self.dialog = Dialog::BatchRun(Box::new(run));
                    }
                    Some(false) => self.dialog = Dialog::None,
                    None => {}
                }
                true
            }
            Dialog::BatchRun(run) => {
                while let Ok(msg) = run.rx.try_recv() {
                    let Some((src, r)) = msg else {
                        run.finished = true;
                        continue;
                    };
                    run.done += 1;
                    match r {
                        Ok(Some(out)) => run.last = Some(out),
                        Ok(None) => {}
                        Err(e) => run.failed.push(format!("{}: {e}", files::display_name(&src))),
                    }
                }
                if !run.finished {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                }
                let close = progress_window(ctx, run);
                if close {
                    let last = run.last.clone();
                    self.dialog = Dialog::None;
                    if self.mode == Mode::Browser {
                        self.reload_listing(last);
                    }
                }
                true
            }
            _ => false,
        }
    }
}

fn start(state: &BatchState) -> RunState {
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let job = Job {
        paths: state.paths.clone(),
        actions: state.actions.clone(),
        folder: (!state.use_input_folder).then(|| PathBuf::from(state.folder.trim())),
        pattern: state.pattern.clone(),
        ext: FORMATS[state.format].1.to_string(),
        quality: state.quality,
        exists: state.exists,
        keep_date: state.keep_date,
    };
    let stop = cancel.clone();
    std::thread::spawn(move || {
        for (k, src) in job.paths.iter().enumerate() {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let r = job.convert(src, k);
            let _ = tx.send(Some((src.clone(), r)));
        }
        let _ = tx.send(None);
    });
    RunState { total: state.paths.len(), done: 0, failed: Vec::new(), last: None, rx, cancel, finished: false }
}

struct Job {
    paths: Vec<PathBuf>,
    actions: Vec<Action>,
    folder: Option<PathBuf>,
    pattern: String,
    ext: String,
    quality: u8,
    exists: usize,
    keep_date: bool,
}

impl Job {
    fn convert(&self, src: &Path, index: usize) -> Result<Option<PathBuf>, String> {
        let d = decode::decode_full(src)?;
        let frames: Vec<(RgbaImage, u32)> = d.frames.into_iter().map(|(img, delay)| (self.actions.iter().fold(img, |img, a| a.apply(&img, 1.0)), delay)).collect();
        let dir = match &self.folder {
            Some(f) => f.clone(),
            None => src.parent().map(Path::to_path_buf).unwrap_or_default(),
        };
        std::fs::create_dir_all(&dir).map_err(|e| format!("output folder: {e}"))?;
        let ext = if self.ext.is_empty() {
            let own = src.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            if imgedit::can_write(Path::new(&format!("x.{own}"))) { own } else { "png".into() }
        } else {
            self.ext.clone()
        };
        let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
        let name = output_name(&self.pattern, &stem, index);
        let mut out = dir.join(format!("{name}.{ext}"));
        if out.exists() {
            match self.exists {
                1 => {}
                2 => return Ok(None),
                _ => {
                    let mut n = 1;
                    while out.exists() {
                        out = dir.join(format!("{name} ({n}).{ext}"));
                        n += 1;
                    }
                }
            }
        }
        imgedit::save(&frames, &out, self.quality)?;
        if self.keep_date {
            if let Ok(t) = std::fs::metadata(src).and_then(|m| m.modified()) {
                if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&out) {
                    let _ = f.set_modified(t);
                }
            }
        }
        Ok(Some(out))
    }
}

fn output_name(pattern: &str, stem: &str, index: usize) -> String {
    let named = pattern.replace("{Filename}", stem);
    let mut out = String::new();
    let mut chars = named.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '#' {
            let mut digits = 1;
            while chars.peek() == Some(&'#') {
                chars.next();
                digits += 1;
            }
            out.push_str(&format!("{:0digits$}", index + 1));
        } else if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            out.push('_');
        } else {
            out.push(c);
        }
    }
    if out.trim().is_empty() { stem.to_string() } else { out }
}

fn batch_window(ctx: &egui::Context, s: &mut BatchState) -> Option<bool> {
    let mut answer = None;
    let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    ensure_preview(ctx, s);
    options::classic_window(ctx, "Batch Convert", Vec2::new(640.0, 430.0), |ui, closed| {
        ui.set_width(640.0);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            for (k, name) in ["Actions", "Output"].iter().enumerate() {
                let on = s.tab == k;
                let text = egui::RichText::new(*name).size(13.0).color(if on { ACCENT } else { INK });
                if ui.add(egui::Button::new(text).frame(on).fill(Color32::WHITE)).clicked() {
                    s.tab = k;
                }
            }
        });
        ui.separator();
        let body = Vec2::new(640.0, 340.0);
        ui.allocate_ui(body, |ui| {
            ui.set_min_size(body);
            if s.tab == 0 { actions_tab(ui, s) } else { output_tab(ui, s) }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(format!("{} image{} selected", s.paths.len(), if s.paths.len() == 1 { "" } else { "s" })).color(MUTED));
        });
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), egui::Sense::hover());
        let cancel = Rect::from_min_size(Pos2::new(row.right() - 96.0, row.top()), Vec2::new(92.0, 28.0));
        let go = cancel.translate(Vec2::new(-100.0, 0.0));
        if options::classic_button(ui, go, "Convert", true) {
            answer = Some(true);
        }
        if options::classic_button(ui, cancel, "Cancel", false) || closed || escape {
            answer = Some(false);
        }
    });
    if answer == Some(true) && !s.use_input_folder && s.folder.trim().is_empty() {
        s.tab = 1;
        return None;
    }
    answer
}

fn actions_tab(ui: &mut egui::Ui, s: &mut BatchState) {
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(230.0);
            ui.strong("Actions applied, in order");
            egui::Frame::new().fill(Color32::WHITE).stroke(Stroke::new(1.0_f32, Color32::from_gray(200))).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                ui.set_min_size(Vec2::new(220.0, 150.0));
                if s.actions.is_empty() {
                    ui.label(egui::RichText::new("None: the images are only converted.").color(MUTED));
                }
                for (k, a) in s.actions.iter().enumerate() {
                    if ui.selectable_label(s.chosen == Some(k), format!("{}. {}", k + 1, a.name())).clicked() {
                        s.chosen = Some(k);
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("batch-add").width(130.0).selected_text(ADDABLE[s.add]).show_ui(ui, |ui| {
                    for (k, name) in ADDABLE.iter().enumerate() {
                        ui.selectable_value(&mut s.add, k, *name);
                    }
                });
                if ui.button("Add").clicked() {
                    s.actions.push(new_action(s.add));
                    s.chosen = Some(s.actions.len() - 1);
                }
            });
            ui.horizontal(|ui| {
                let k = s.chosen.filter(|&k| k < s.actions.len());
                if ui.add_enabled(k.is_some(), egui::Button::new("Remove")).clicked() {
                    if let Some(k) = k {
                        s.actions.remove(k);
                        s.chosen = if s.actions.is_empty() { None } else { Some(k.min(s.actions.len() - 1)) };
                    }
                }
                if ui.add_enabled(k.is_some_and(|k| k > 0), egui::Button::new("Up")).clicked() {
                    if let Some(k) = k {
                        s.actions.swap(k, k - 1);
                        s.chosen = Some(k - 1);
                    }
                }
                if ui.add_enabled(k.is_some_and(|k| k + 1 < s.actions.len()), egui::Button::new("Down")).clicked() {
                    if let Some(k) = k {
                        s.actions.swap(k, k + 1);
                        s.chosen = Some(k + 1);
                    }
                }
                if ui.add_enabled(!s.actions.is_empty(), egui::Button::new("Clear")).clicked() {
                    s.actions.clear();
                    s.chosen = None;
                }
            });
        });
        ui.add_space(12.0);
        ui.vertical(|ui| {
            ui.set_width(380.0);
            match s.chosen.and_then(|k| s.actions.get_mut(k)) {
                Some(a) => action_settings(ui, a),
                None => {
                    ui.label(egui::RichText::new("Add an action, or pick one to change its settings.").color(MUTED));
                }
            }
            ui.add_space(8.0);
            ui.strong("Preview");
            ui.horizontal(|ui| {
                let ((bw, bh), (aw, ah)) = s.sizes;
                for (label, tex) in [(format!("Before: {bw} x {bh}"), &s.before), (format!("After: about {aw} x {ah}"), &s.after)] {
                    ui.vertical(|ui| {
                        ui.label(label);
                        let (r, _) = ui.allocate_exact_size(Vec2::new(180.0, 130.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, 0.0, Color32::WHITE);
                        ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0_f32, Color32::from_gray(200)), egui::StrokeKind::Inside);
                        if let Some(t) = tex {
                            let size = t.size_vec2();
                            let k = (r.width() / size.x).min(r.height() / size.y).min(1.0);
                            ui.painter().image(t.id(), Rect::from_center_size(r.center(), size * k), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                        }
                    });
                }
            });
        });
    });
}

fn action_settings(ui: &mut egui::Ui, a: &mut Action) {
    ui.strong(a.name());
    match a {
        Action::Crop { x, y, w, h } => {
            egui::Grid::new("crop").num_columns(4).spacing([8.0, 6.0]).show(ui, |ui| {
                ui.label("X:");
                ui.add(egui::DragValue::new(x).range(0..=65535));
                ui.label("Y:");
                ui.add(egui::DragValue::new(y).range(0..=65535));
                ui.end_row();
                ui.label("Width:");
                ui.add(egui::DragValue::new(w).range(1..=65535));
                ui.label("Height:");
                ui.add(egui::DragValue::new(h).range(1..=65535));
                ui.end_row();
            });
            ui.label(egui::RichText::new("In pixels; the area is kept inside each image.").color(MUTED));
        }
        Action::Resize(spec) => {
            egui::Grid::new("bresize").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                ui.label("Unit:");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut spec.percent, false, "Pixels");
                    ui.radio_value(&mut spec.percent, true, "Percent");
                });
                ui.end_row();
                let max = if spec.percent { 1000.0 } else { 32768.0 };
                ui.label("Width:");
                if ui.add(egui::DragValue::new(&mut spec.w).range(1.0..=max)).changed() && spec.keep_ratio && spec.percent {
                    spec.h = spec.w;
                }
                ui.end_row();
                ui.label("Height:");
                if ui.add(egui::DragValue::new(&mut spec.h).range(1.0..=max)).changed() && spec.keep_ratio && spec.percent {
                    spec.w = spec.h;
                }
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut spec.keep_ratio, "Keep ratio (fit inside)");
                ui.end_row();
                ui.label("Resample:");
                egui::ComboBox::from_id_salt("bresample").selected_text(imgedit::FILTERS[spec.filter as usize]).show_ui(ui, |ui| {
                    for (k, f) in imgedit::FILTERS.iter().enumerate() {
                        ui.selectable_value(&mut spec.filter, k as u8, *f);
                    }
                });
                ui.end_row();
            });
        }
        Action::Adjust(adj) => {
            egui::Grid::new("badjust").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                for (name, v) in [("Brightness:", &mut adj.brightness), ("Contrast:", &mut adj.contrast), ("Saturation:", &mut adj.saturation)] {
                    ui.label(name);
                    ui.add(egui::Slider::new(v, -100..=100));
                    ui.end_row();
                }
                ui.label("Gamma:");
                ui.add(egui::Slider::new(&mut adj.gamma, 0.1..=4.0).fixed_decimals(2));
                ui.end_row();
            });
        }
        _ => {
            ui.label(egui::RichText::new("No settings.").color(MUTED));
        }
    }
}

fn output_tab(ui: &mut egui::Ui, s: &mut BatchState) {
    egui::Grid::new("output").num_columns(2).spacing([12.0, 10.0]).show(ui, |ui| {
        ui.label("Folder:");
        ui.vertical(|ui| {
            ui.radio_value(&mut s.use_input_folder, true, "Use the folder of each image");
            ui.horizontal(|ui| {
                ui.radio_value(&mut s.use_input_folder, false, "");
                ui.add_enabled(!s.use_input_folder, egui::TextEdit::singleline(&mut s.folder).desired_width(330.0).text_color(LIST_INK));
                if ui.add_enabled(!s.use_input_folder, egui::Button::new("Browse...")).clicked() {
                    if let Some(f) = rfd::FileDialog::new().set_title("Output folder").set_directory(&s.folder).pick_folder() {
                        s.folder = f.display().to_string();
                    }
                }
            });
        });
        ui.end_row();
        ui.label("File name:");
        ui.vertical(|ui| {
            ui.add(egui::TextEdit::singleline(&mut s.pattern).desired_width(260.0).text_color(LIST_INK));
            ui.label(egui::RichText::new("{Filename} is the original name; # is a counter (### gives 001, 002...).").color(MUTED));
            let ext = FORMATS[s.format].1;
            let first = s.paths.first().and_then(|p| p.file_stem()).map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
            let own = s.paths.first().and_then(|p| p.extension()).map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            ui.label(egui::RichText::new(format!("First file: {}.{}", output_name(&s.pattern, &first, 0), if ext.is_empty() { own.as_str() } else { ext })).color(MUTED));
        });
        ui.end_row();
        ui.label("Format:");
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("bformat").width(170.0).selected_text(FORMATS[s.format].0).show_ui(ui, |ui| {
                for (k, (name, _)) in FORMATS.iter().enumerate() {
                    ui.selectable_value(&mut s.format, k, *name);
                }
            });
            if matches!(FORMATS[s.format].1, "jpg" | "") {
                ui.label("JPEG quality:");
                ui.add(egui::Slider::new(&mut s.quality, 10..=100));
            }
        });
        ui.end_row();
        ui.label("If the file exists:");
        egui::ComboBox::from_id_salt("bexists").width(170.0).selected_text(EXISTS[s.exists]).show_ui(ui, |ui| {
            for (k, name) in EXISTS.iter().enumerate() {
                ui.selectable_value(&mut s.exists, k, *name);
            }
        });
        ui.end_row();
        ui.label("");
        ui.checkbox(&mut s.keep_date, "Keep the original date and time");
        ui.end_row();
    });
    ui.add_space(8.0);
    ui.label(egui::RichText::new("Formats that can't be written (AVIF, HEIC, JPEG XL, SVG, PSD...) become PNG when \"Keep original format\" is chosen.").color(MUTED));
}

fn ensure_preview(ctx: &egui::Context, s: &mut BatchState) {
    if s.base.is_none() {
        if let Some(Ok(d)) = s.paths.first().map(|p| decode::decode_full(p)) {
            if let Some((img, _)) = d.frames.into_iter().next() {
                let (d_w, d_h) = img.dimensions();
                let k = (PREVIEW_SIDE as f32 / img.width().max(img.height()) as f32).min(1.0);
                let small = if k < 1.0 { image::imageops::resize(&img, ((img.width() as f32 * k) as u32).max(1), ((img.height() as f32 * k) as u32).max(1), image::imageops::FilterType::Triangle) } else { img };
                s.before = Some(ctx.load_texture("batch-before", to_color_image(&small), egui::TextureOptions::LINEAR));
                s.sizes.0 = (d_w, d_h);
                s.base = Some((small, k));
            }
        }
    }
    if s.after_for.as_ref() != Some(&s.actions) {
        if let Some((base, k)) = &s.base {
            let out = s.actions.iter().fold(base.clone(), |img, a| a.apply(&img, *k));
            s.sizes.1 = ((out.width() as f32 / k).round() as u32, (out.height() as f32 / k).round() as u32);
            s.after = Some(ctx.load_texture("batch-after", to_color_image(&out), egui::TextureOptions::LINEAR));
        }
        s.after_for = Some(s.actions.clone());
    }
}

fn progress_window(ctx: &egui::Context, run: &mut RunState) -> bool {
    let mut close = false;
    options::classic_window(ctx, "Batch Convert", Vec2::new(420.0, 160.0), |ui, closed| {
        ui.set_width(420.0);
        ui.add_space(8.0);
        let label = if run.finished {
            if run.cancel.load(Ordering::Relaxed) { format!("Stopped after {} of {} images.", run.done, run.total) } else { format!("Done: {} of {} images converted.", run.done - run.failed.len(), run.total) }
        } else {
            format!("Converting {} of {}...", (run.done + 1).min(run.total), run.total)
        };
        ui.label(label);
        ui.add(egui::ProgressBar::new(run.done as f32 / run.total.max(1) as f32).desired_width(400.0));
        if !run.failed.is_empty() {
            ui.label(egui::RichText::new(format!("{} could not be converted:", run.failed.len())).color(Color32::from_rgb(180, 30, 30)));
            egui::ScrollArea::vertical().max_height(80.0).show(ui, |ui| {
                for f in &run.failed {
                    ui.label(f);
                }
            });
        }
        ui.add_space(8.0);
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), egui::Sense::hover());
        let r = Rect::from_min_size(Pos2::new(row.right() - 96.0, row.top()), Vec2::new(92.0, 28.0));
        if run.finished {
            if options::classic_button(ui, r, "Close", true) || closed {
                close = true;
            }
        } else if options::classic_button(ui, r, "Cancel", false) || closed {
            run.cancel.store(true, Ordering::Relaxed);
        }
    });
    if run.finished && ctx.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    close
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_with_actions_and_output_settings() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples").join("sample.jpg");
        let out = std::env::temp_dir().join(format!("pb-batch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let job = Job {
            paths: vec![src.clone()],
            actions: vec![Action::Resize(ResizeSpec { percent: true, w: 50.0, h: 50.0, keep_ratio: true, filter: 3 }), Action::RotateRight],
            folder: Some(out.clone()),
            pattern: "{Filename}_##".into(),
            ext: "png".into(),
            quality: 90,
            exists: 2,
            keep_date: true,
        };
        let written = job.convert(&src, 0).expect("converted").expect("written");
        assert_eq!(written, out.join("sample_01.png"));
        let (w, h) = image::image_dimensions(&written).unwrap();
        let (sw, sh) = image::image_dimensions(&src).unwrap();
        assert_eq!((w, h), (sh / 2, sw / 2), "half size, then turned");
        assert_eq!(job.convert(&src, 0).unwrap(), None, "skipped: already there");
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn names_follow_the_pattern() {
        assert_eq!(super::output_name("{Filename}", "photo", 0), "photo");
        assert_eq!(super::output_name("{Filename}_small", "photo", 4), "photo_small");
        assert_eq!(super::output_name("img###", "photo", 4), "img005");
        assert_eq!(super::output_name("a/b", "photo", 0), "a_b");
    }
}
