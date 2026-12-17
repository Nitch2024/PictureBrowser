
use super::*;
use crate::imgedit::{self, Action, Adjust, ResizeSpec, SaveFormat};
use image::RgbaImage;

pub(super) struct Edit {
    pub path: PathBuf,
    pub frames: Vec<(RgbaImage, u32)>,
    undo: Vec<Vec<(RgbaImage, u32)>>,
    pub modified: bool,
}

#[derive(Clone, PartialEq)]
pub(super) enum Leave {
    Moved,
    Document { path: PathBuf, start_at_end: bool },
    Browser,
    CloseAll,
    Exit,
}

const UNDO_STEPS: usize = 10;
const PREVIEW_SIDE: u32 = 1600;

impl App {
    fn begin_edit(&mut self) -> bool {
        let Some(path) = self.images.get(self.current).cloned() else { return false };
        if self.edit.as_ref().is_some_and(|e| e.path == path) {
            return true;
        }
        match decode::decode_full(&path) {
            Ok(d) => {
                self.edit = Some(Edit { path, frames: d.frames, undo: Vec::new(), modified: false });
                true
            }
            Err(e) => {
                self.dialog = Dialog::Message(format!("The image can't be edited: {e}"));
                false
            }
        }
    }

    pub(super) fn edit_apply(&mut self, ctx: &egui::Context, action: Action) {
        if !self.begin_edit() {
            return;
        }
        if let Some(e) = self.edit.as_mut() {
            let before = e.frames.clone();
            e.frames = e.frames.iter().map(|(img, d)| (action.apply(img, 1.0), *d)).collect();
            e.undo.push(before);
            if e.undo.len() > UNDO_STEPS {
                e.undo.remove(0);
            }
            e.modified = true;
        }
        self.crop_mode = false;
        self.crop_sel = None;
        self.show_edit(ctx);
    }

    pub(super) fn edit_undo(&mut self, ctx: &egui::Context) {
        let Some(path) = self.images.get(self.current) else { return };
        let Some(e) = self.edit.as_mut().filter(|e| &e.path == path) else { return };
        if let Some(prev) = e.undo.pop() {
            e.frames = prev;
            e.modified = !e.undo.is_empty();
            self.show_edit(ctx);
        }
    }

    fn show_edit(&mut self, ctx: &egui::Context) {
        let Some(e) = &self.edit else { return };
        let max_side = ctx.input(|i| i.max_texture_side) as u32;
        let (w, h) = e.frames.first().map(|(f, _)| f.dimensions()).unwrap_or((1, 1));
        let frames = e
            .frames
            .iter()
            .enumerate()
            .map(|(k, (img, delay))| {
                let shown = if img.width() > max_side || img.height() > max_side {
                    let s = max_side as f32 / img.width().max(img.height()) as f32;
                    image::imageops::resize(img, ((img.width() as f32 * s) as u32).max(1), ((img.height() as f32 * s) as u32).max(1), image::imageops::FilterType::Triangle)
                } else {
                    img.clone()
                };
                (ctx.load_texture(format!("edit{k}:{}", e.path.display()), to_color_image(&shown), egui::TextureOptions::LINEAR), *delay)
            })
            .collect();
        let old = self.cache.remove(&e.path);
        let depth = old.as_ref().and_then(|v| v.props.rsplit('x').next().map(str::to_string)).unwrap_or_else(|| "16M".into());
        let view = ViewImage {
            frames,
            size: Vec2::new(w as f32, h as f32),
            props: format!("{w}x{h}x{depth}"),
            format: old.as_ref().map(|v| v.format).or_else(|| Format::from_path(&e.path)).unwrap_or(Format::Png),
            decoder: old.as_ref().map(|v| v.decoder).unwrap_or("edited"),
            secs: old.as_ref().map(|v| v.secs).unwrap_or(0.0),
        };
        self.cache.insert(e.path.clone(), view);
        self.frame = 0;
    }

    pub(super) fn save_edit(&mut self) -> bool {
        let Some(e) = self.edit.as_ref() else { return true };
        let target = if imgedit::can_write(&e.path) {
            e.path.clone()
        } else {
            let stem = e.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
            let mut dlg = rfd::FileDialog::new().set_title("Save As").set_file_name(format!("{stem}.png"));
            if let Some(dir) = e.path.parent() {
                dlg = dlg.set_directory(dir);
            }
            match dlg.add_filter("PNG", &["png"]).add_filter("JPEG", &["jpg"]).add_filter("WebP (lossless)", &["webp"]).add_filter("TIFF", &["tif"]).add_filter("BMP", &["bmp"]).save_file() {
                Some(p) if imgedit::can_write(&p) => p,
                Some(p) => p.with_extension("png"),
                None => return false,
            }
        };
        match imgedit::save(&e.frames, &target, 90) {
            Ok(()) => {
                if let Some(e) = self.edit.as_mut() {
                    e.modified = false;
                    e.undo.clear();
                }
                self.thumbs.remove(&target);
                self.previews.remove(&target);
                if let Some(&i) = self.index_of.get(&target) {
                    self.entries[i].props.clear();
                }
                true
            }
            Err(err) => {
                self.dialog = Dialog::Message(format!("The image could not be saved:\n{err}"));
                false
            }
        }
    }

    pub(super) fn quick_save_menu(&mut self, ui: &mut egui::Ui, source: &Path) {
        if self.settings.quick_save_formats.is_empty() {
            return;
        }
        let chosen = ui.menu_button("Save As", |ui| {
            SaveFormat::ALL.into_iter()
                .filter(|format| self.settings.quick_save_formats.contains(format))
                .find(|format| ui.button(format.label()).clicked())
                .inspect(|_| ui.close_menu())
        }).inner.flatten();
        if let Some(format) = chosen {
            self.dialog = Dialog::QuickSave { source: source.to_path_buf(), format };
        }
    }

    pub(super) fn quick_save_as(&mut self, source: &Path, format: SaveFormat) {
        let extension = format.extensions()[0];
        let stem = source.file_stem().unwrap_or(std::ffi::OsStr::new("image")).to_string_lossy();
        let suffix = if source.extension().is_some_and(|ext| ext.eq_ignore_ascii_case(extension)) { " copy" } else { "" };
        let mut dialog = rfd::FileDialog::new()
            .set_title("Save As")
            .set_file_name(format!("{stem}{suffix}.{extension}"))
            .add_filter(format.label(), format.extensions());
        if let Some(folder) = source.parent() {
            dialog = dialog.set_directory(folder);
        }
        let Some(target) = dialog.save_file() else { return };
        if !format.matches_path(&target) {
            self.dialog = Dialog::Message(format!("Use the .{extension} extension to save as {}.", format.label()));
            return;
        }
        let result = if let Some(edit) = self.edit.as_ref().filter(|edit| edit.path == source) {
            imgedit::save(&edit.frames, &target, 90)
        } else {
            decode::decode_full(source).and_then(|image| imgedit::save(&image.frames, &target, 90))
        };
        if let Err(error) = result {
            self.dialog = Dialog::Message(format!("The image could not be saved:\n{error}"));
            return;
        }
        let target = std::fs::canonicalize(&target).map(strip_verbatim).unwrap_or(target);
        if let Some(edit) = self.edit.as_mut().filter(|edit| edit.path == target) {
            edit.modified = false;
            edit.undo.clear();
        } else {
            self.cache.remove(&target);
            self.errors.remove(&target);
            if self.mode == Mode::Viewer && self.images.get(self.current) == Some(&target) {
                self.ensure_loaded(&target);
            }
        }
        if target.parent() == Some(self.folder.as_path()) {
            self.reload_listing(self.focused_path());
        }
    }

    pub(super) fn leaving_edit(&mut self, how: Leave) -> bool {
        self.crop_mode = false;
        self.crop_sel = None;
        let here = self.images.get(self.current).cloned();
        let Some(e) = &self.edit else { return false };
        if how == Leave::Moved && here.as_ref() == Some(&e.path) {
            return false;
        }
        if e.modified {
            self.dialog = Dialog::SaveEdit { path: e.path.clone(), how };
            return true;
        }
        self.edit = None;
        false
    }

    pub(super) fn answer_save_edit(&mut self, ctx: &egui::Context, path: PathBuf, how: Leave, answer: usize) {
        self.dialog = Dialog::None;
        match answer {
            0 | 1 => {
                if answer == 0 && !self.save_edit() {
                    if matches!(self.dialog, Dialog::None) && how == Leave::Moved {
                        self.go_back_to_edit(&path);
                    }
                    return;
                }
                if answer == 1 {
                    self.cache.remove(&path);
                }
                self.edit = None;
                match how {
                    Leave::Moved => {}
                    Leave::Document { path, start_at_end } => {
                        self.show_document(&path, start_at_end);
                        ctx.request_repaint();
                    }
                    Leave::Browser => self.back_to_browser(),
                    Leave::CloseAll => self.close_all_viewers(),
                    Leave::Exit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                }
            }
            _ => {
                if how == Leave::Moved {
                    self.go_back_to_edit(&path);
                }
            }
        }
    }

    fn go_back_to_edit(&mut self, path: &Path) {
        if let Some(i) = self.images.iter().position(|p| p == path) {
            self.current = i;
            if self.mode != Mode::Viewer {
                self.enter_viewer();
            }
            self.show_current();
        }
    }

    pub(super) fn crop_button(&mut self, ctx: &egui::Context) {
        if self.crop_mode {
            self.apply_crop(ctx);
        } else {
            self.crop_mode = true;
            self.crop_sel = None;
        }
    }

    pub(super) fn apply_crop(&mut self, ctx: &egui::Context) {
        let Some(sel) = self.crop_sel.take() else {
            self.crop_mode = false;
            return;
        };
        if !self.begin_edit() {
            return;
        }
        let Some((w, h)) = self.edit.as_ref().and_then(|e| e.frames.first()).map(|(f, _)| f.dimensions()) else { return };
        let x0 = (sel.min.x.clamp(0.0, 1.0) * w as f32).round() as u32;
        let y0 = (sel.min.y.clamp(0.0, 1.0) * h as f32).round() as u32;
        let x1 = (sel.max.x.clamp(0.0, 1.0) * w as f32).round() as u32;
        let y1 = (sel.max.y.clamp(0.0, 1.0) * h as f32).round() as u32;
        if x1 > x0 + 1 && y1 > y0 + 1 {
            self.edit_apply(ctx, Action::Crop { x: x0, y: y0, w: x1 - x0, h: y1 - y0 });
        }
        self.crop_mode = false;
    }

    pub(super) fn open_resize(&mut self) {
        if !self.begin_edit() {
            return;
        }
        let Some((w, h)) = self.edit.as_ref().and_then(|e| e.frames.first()).map(|(f, _)| f.dimensions()) else { return };
        self.dialog = Dialog::Resize { spec: ResizeSpec { percent: false, w: w as f32, h: h as f32, keep_ratio: true, filter: 3 }, size: (w, h) };
    }

    pub(super) fn open_adjust(&mut self) {
        if !self.begin_edit() {
            return;
        }
        let Some((img, _)) = self.edit.as_ref().and_then(|e| e.frames.first()) else { return };
        let s = (PREVIEW_SIDE as f32 / img.width().max(img.height()) as f32).min(1.0);
        let base = if s < 1.0 { image::imageops::resize(img, ((img.width() as f32 * s) as u32).max(1), ((img.height() as f32 * s) as u32).max(1), image::imageops::FilterType::Triangle) } else { img.clone() };
        self.adjust_preview = None;
        self.dialog = Dialog::AdjustImage { adjust: Adjust::default(), base: Box::new(base), shown: None };
    }

    pub(super) fn edit_dialogs(&mut self, ctx: &egui::Context) -> bool {
        let mut result: Option<Option<Action>> = None;
        let mut save_answer: Option<(PathBuf, Leave, usize)> = None;
        match &mut self.dialog {
            Dialog::SaveEdit { path, how } => {
                let text = format!("Save changes to \"{}\"?", files::display_name(path));
                if let Some(k) = dialogs::ask(ctx, "Picture Browser", skin::icon("warning"), &text, &["Yes", "No", "Cancel"], 2) {
                    save_answer = Some((path.clone(), how.clone(), k));
                }
            }
            Dialog::Resize { spec, size } => {
                if let Some(ok) = resize_window(ctx, spec, *size) {
                    result = Some(ok.then(|| {
                        let (w, h) = spec.size_for(size.0, size.1);
                        Action::Resize(ResizeSpec { percent: false, w: w as f32, h: h as f32, keep_ratio: false, filter: spec.filter })
                    }));
                }
            }
            Dialog::AdjustImage { adjust, base, shown } => {
                let (answer, changed) = adjust_window(ctx, adjust);
                if changed || shown.is_none() {
                    let img = imgedit::adjust(base, adjust);
                    self.adjust_preview = Some(ctx.load_texture("adjust-preview", to_color_image(&img), egui::TextureOptions::LINEAR));
                    *shown = Some(*adjust);
                }
                if let Some(ok) = answer {
                    let a = *adjust;
                    result = Some((ok && a != Adjust::default()).then_some(Action::Adjust(a)));
                }
            }
            _ => return false,
        }
        if let Some((path, how, k)) = save_answer {
            self.answer_save_edit(ctx, path, how, k);
        }
        if let Some(action) = result {
            self.dialog = Dialog::None;
            self.adjust_preview = None;
            if let Some(a) = action {
                self.edit_apply(ctx, a);
            }
        }
        true
    }
}

fn resize_window(ctx: &egui::Context, spec: &mut ResizeSpec, size: (u32, u32)) -> Option<bool> {
    let mut answer = None;
    let (enter, escape) = ctx.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    options::classic_window(ctx, "Resize", Vec2::new(340.0, 210.0), |ui, closed| {
        ui.set_width(340.0);
        ui.add_space(8.0);
        egui::Grid::new("resize").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label("Current size:");
            ui.label(format!("{} x {} pixels", size.0, size.1));
            ui.end_row();
            ui.label("Unit:");
            ui.horizontal(|ui| {
                let was = spec.percent;
                ui.radio_value(&mut spec.percent, false, "Pixels");
                ui.radio_value(&mut spec.percent, true, "Percent");
                if was != spec.percent {
                    let (w, h) = (size.0 as f32, size.1 as f32);
                    if spec.percent {
                        spec.w = (spec.w / w * 100.0).round();
                        spec.h = (spec.h / h * 100.0).round();
                    } else {
                        spec.w = (spec.w / 100.0 * w).round();
                        spec.h = (spec.h / 100.0 * h).round();
                    }
                }
            });
            ui.end_row();
            let ratio = size.1 as f32 / size.0.max(1) as f32;
            let max = if spec.percent { 1000.0 } else { 32768.0 };
            ui.label("Width:");
            if ui.add(egui::DragValue::new(&mut spec.w).range(1.0..=max).speed(1.0)).changed() && spec.keep_ratio {
                spec.h = if spec.percent { spec.w } else { (spec.w * ratio).round().max(1.0) };
            }
            ui.end_row();
            ui.label("Height:");
            if ui.add(egui::DragValue::new(&mut spec.h).range(1.0..=max).speed(1.0)).changed() && spec.keep_ratio {
                spec.w = if spec.percent { spec.h } else { (spec.h / ratio).round().max(1.0) };
            }
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut spec.keep_ratio, "Keep ratio");
            ui.end_row();
            ui.label("Resample:");
            egui::ComboBox::from_id_salt("resample").selected_text(imgedit::FILTERS[spec.filter as usize]).show_ui(ui, |ui| {
                for (k, f) in imgedit::FILTERS.iter().enumerate() {
                    ui.selectable_value(&mut spec.filter, k as u8, *f);
                }
            });
            ui.end_row();
            let (nw, nh) = spec.size_for(size.0, size.1);
            ui.label("New size:");
            ui.label(format!("{nw} x {nh} pixels"));
            ui.end_row();
        });
        ui.add_space(10.0);
        if dialog_buttons(ui, &mut answer) || enter {
            answer.get_or_insert(true);
        }
        if closed || escape {
            answer = Some(false);
        }
    });
    answer
}

fn adjust_window(ctx: &egui::Context, a: &mut Adjust) -> (Option<bool>, bool) {
    let mut answer = None;
    let mut changed = false;
    let (enter, escape) = ctx.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    options::classic_window(ctx, "Adjust", Vec2::new(360.0, 200.0), |ui, closed| {
        ui.set_width(360.0);
        ui.add_space(8.0);
        egui::Grid::new("adjust").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            for (name, v) in [("Brightness:", &mut a.brightness), ("Contrast:", &mut a.contrast), ("Saturation:", &mut a.saturation)] {
                ui.label(name);
                changed |= ui.add(egui::Slider::new(v, -100..=100)).changed();
                ui.end_row();
            }
            ui.label("Gamma:");
            changed |= ui.add(egui::Slider::new(&mut a.gamma, 0.1..=4.0).fixed_decimals(2)).changed();
            ui.end_row();
        });
        ui.add_space(6.0);
        if ui.button("Reset").clicked() {
            *a = Adjust::default();
            changed = true;
        }
        ui.add_space(6.0);
        if dialog_buttons(ui, &mut answer) || enter {
            answer.get_or_insert(true);
        }
        if closed || escape {
            answer = Some(false);
        }
    });
    (answer, changed)
}

fn dialog_buttons(ui: &mut egui::Ui, answer: &mut Option<bool>) -> bool {
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), egui::Sense::hover());
    let cancel = Rect::from_min_size(Pos2::new(row.right() - 96.0, row.top()), Vec2::new(92.0, 28.0));
    let ok = cancel.translate(Vec2::new(-100.0, 0.0));
    if options::classic_button(ui, ok, "OK", true) {
        *answer = Some(true);
    }
    if options::classic_button(ui, cancel, "Cancel", false) {
        *answer = Some(false);
    }
    false
}
