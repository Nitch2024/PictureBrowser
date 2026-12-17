
use super::*;
use egui::{Align2, Key, Sense};

type Action = Box<dyn FnOnce(&mut App)>;

impl App {
    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        #[cfg(windows)]
        if let Dialog::FileDefaults(receiver) = &self.dialog {
            use std::sync::mpsc::TryRecvError;
            match receiver.try_recv() {
                Ok(errors) if errors.is_empty() => self.dialog = Dialog::None,
                Ok(errors) => self.dialog = Dialog::Message(errors.join("\n")),
                Err(TryRecvError::Disconnected) => {
                    self.dialog = Dialog::Message("The Windows picker could not finish.".into());
                }
                Err(TryRecvError::Empty) => return,
            }
        }
        if !matches!(self.dialog, Dialog::None) {
            block_rest(ctx);
        }
        if matches!(self.dialog, Dialog::Options(_)) {
            let (close, apply, association) = self.options_window(ctx);
            if let Some(s) = apply {
                self.apply_options(s);
            }
            if close {
                self.dialog = Dialog::None;
                ctx.data_mut(|d| d.remove::<Vec2>(egui::Id::new(("dialog-moved", "Options"))));
            }
            if let Some(result) = association {
                self.dialog = match result {
                    #[cfg(windows)]
                    Ok(pending) if !pending.is_empty() => {
                        Dialog::FileDefaults(crate::default_picker::open_remaining(pending, ctx.clone()))
                    }
                    Ok(_) => Dialog::Message("Picture Browser is the default for all supported formats.".into()),
                    Err(err) => Dialog::Message(format!("Registration failed:\n{err}")),
                };
            }
            return;
        }
        if self.edit_dialogs(ctx) || self.batch_dialogs(ctx) {
            return;
        }
        let mut close = false;
        let mut action: Option<Action> = None;
        let center = ctx.screen_rect().center();
        let enter = ctx.input(|i| i.key_pressed(Key::Enter));
        let escape = ctx.input(|i| i.key_pressed(Key::Escape));
        let recycle = !self.settings.no_recycle;
        match &mut self.dialog {
            Dialog::None => {}
            #[cfg(windows)]
            Dialog::FileDefaults(_) => {}
            Dialog::Message(text) => {
                let text = text.clone();
                if message_box(ctx, "Picture Browser", skin::icon("info"), &text, None, &["OK"], 0).is_some() {
                    close = true;
                }
            }
            Dialog::Rename { path, text } => {
                let p = path.clone();
                let label = format!("Rename \"{}\" to:", files::display_name(&p));
                match message_box(ctx, "Rename", None, &label, Some(Field { value: text, file_name: true, note: None }), &["OK", "Cancel"], 1) {
                    Some(0) => {
                        let name = text.trim().to_string();
                        action = Some(Box::new(move |app: &mut App| app.rename(&p, &name)));
                        close = true;
                    }
                    Some(_) => close = true,
                    None => {}
                }
            }
            Dialog::Delete { paths } => {
                let paths = paths.clone();
                let text = match (paths.len(), recycle) {
                    (1, true) => format!("Are you sure you want to send \"{}\" to the Recycle Bin?", files::display_name(&paths[0])),
                    (1, false) => format!("Are you sure you want to permanently delete \"{}\"?", files::display_name(&paths[0])),
                    (n, true) => format!("Are you sure you want to send these {n} items to the Recycle Bin?"),
                    (n, false) => format!("Are you sure you want to permanently delete these {n} items?"),
                };
                match message_box(ctx, "Confirm File Delete", skin::icon("warning"), &text, None, &["Yes", "No"], 1) {
                    Some(0) => {
                        action = Some(Box::new(move |app: &mut App| app.do_delete(paths)));
                        close = true;
                    }
                    Some(_) => close = true,
                    None => {}
                }
            }
            Dialog::Options(_) | Dialog::Batch(_) | Dialog::BatchRun(_) | Dialog::Resize { .. } | Dialog::AdjustImage { .. } | Dialog::SaveEdit { .. } => {}
            Dialog::QuickSave { source, format } => {
                let (source, format) = (source.clone(), *format);
                action = Some(Box::new(move |app| app.quick_save_as(&source, format)));
                close = true;
            }
            Dialog::Describe { paths, text } => {
                let count = paths.len();
                let first = paths.first().map(|p| files::display_name(p)).unwrap_or_default();
                let label = if count == 1 { format!("Description of \"{first}\":") } else { format!("Description for these {count} files:") };
                let note = "Saved in the folder's descript.ion file; shown in the Description column.";
                match message_box(ctx, "Describe", None, &label, Some(Field { value: text, file_name: false, note: Some(note) }), &["OK", "Cancel"], 1) {
                    Some(0) => {
                        let (p, t) = (paths.clone(), text.clone());
                        action = Some(Box::new(move |app: &mut App| app.save_description(&p, &t)));
                        close = true;
                    }
                    Some(_) => close = true,
                    None => {}
                }
            }
            Dialog::Help => {
                modal(ctx, "Help", center, |ui| {
                    ui.set_max_width(460.0);
                    ui.strong("Browsing");
                    ui.label("Pick a folder in the tree or type it in the path box. The list shows its files; image files are tinted by format. Click once to preview, double-click or press Enter to view.");
                    ui.add_space(4.0);
                    ui.strong("Viewing");
                    ui.label("Left / Right, PageUp / PageDn or the mouse wheel move between images. NUMPAD + and - zoom, * fits the window, / shows actual size. Ctrl+F toggles full screen; Enter goes back to the browser.");
                    ui.add_space(4.0);
                    ui.strong("Files");
                    ui.label("Cut, Copy and Paste work with Explorer too. Copy to / Move to pick a folder. Describe adds a note shown in the Description column. Convert saves copies in another format.");
                    ui.add_space(4.0);
                    ui.strong("Formats");
                    ui.label("AVIF, WebP, JPEG XL and HEIC open alongside JPEG, PNG, GIF, BMP, TIFF and more (Help > About lists them all).");
                    ui.add_space(6.0);
                    if ui.button("   OK   ").clicked() || escape || enter {
                        close = true;
                    }
                });
            }
            Dialog::Keys => {
                modal(ctx, "Keyboard", center, |ui| {
                    ui.columns(2, |cols| {
                        for (col, title, keys) in [
                            (0, "Browser", &[
                                ("Enter", "Open / view"), ("Backspace", "Up one folder"), ("F2", "Rename"), ("DEL", "Delete"),
                                ("Ctrl+X / C / V", "Cut / copy / paste files"), ("Alt+C / Alt+M", "Copy / move to folder"),
                                ("Ctrl+D", "Describe"), ("Ctrl+P", "Print"), ("Ctrl+F", "Convert"),
                                ("F5 / Shift+F5", "Refresh / rebuild thumbnails"), ("F8-F12", "View mode"),
                                ("NumPad 0-6", "Sort order"),
                            ][..]),
                            (1, "Viewer", &[
                                ("Right / PageDn / Space", "Next image"), ("Left / PageUp / Bksp", "Previous image"),
                                ("Home / End", "First / last image"), ("Shift+PageDn / PageUp", "Next / previous page"),
                                ("NUMPAD + / -", "Zoom more / less"), ("NUMPAD * / /", "Best fit / actual size"),
                                ("Ctrl+F", "Full screen"), ("Ctrl+C", "Copy image"),
                                ("Insert", "Open a file"), ("Ctrl+Q", "Close"), ("Enter", "Browse"), ("F5", "Reload"),
                                ("Ctrl+P", "Print"), ("Alt+X", "Exit"),
                            ][..]),
                        ] {
                            let ui = &mut cols[col];
                            ui.strong(title);
                            egui::Grid::new(("keys", col)).spacing([12.0, 2.0]).show(ui, |ui| {
                                for (k, what) in keys {
                                    ui.label(egui::RichText::new(*k).color(TITLE));
                                    ui.label(*what);
                                    ui.end_row();
                                }
                            });
                        }
                    });
                    ui.add_space(6.0);
                    if ui.button("   OK   ").clicked() || escape || enter {
                        close = true;
                    }
                });
            }
            Dialog::About => {
                modal(ctx, "About", center, |ui| {
                    ui.strong("Picture Browser");
                    ui.label("A fast folder browser and image viewer.");
                    ui.label("Icons: Windows' own, read from this computer's Windows.");
                    ui.add_space(6.0);
                    egui::Grid::new("formats").striped(true).spacing([14.0, 3.0]).show(ui, |ui| {
                        for (name, exts, how) in [
                            ("AVIF", "avif", "built in (Rust AV1 decoder)"),
                            ("WebP", "webp", "built in, animation too"),
                            ("JPEG XL", "jxl", "built in (Rust decoder)"),
                            ("HEIC / HEIF", "heic heif hif", heic_status()),
                            ("SVG", "svg svgz", "built in (vector, drawn sharp at any zoom up to 8192 px)"),
                            ("JPEG", "jpg jpeg jfif", "built in"),
                            ("PNG", "png", "built in"),
                            ("GIF", "gif", "built in, animation too"),
                            ("BMP", "bmp dib", "built in"),
                            ("TIFF", "tif tiff", "built in"),
                            ("Targa", "tga", "built in"),
                            ("Icons", "ico cur", "built in"),
                            ("PNM", "pbm pgm ppm", "built in"),
                            ("DDS, HDR, QOI", "dds hdr qoi", "built in"),
                            ("PCX, PSD", "pcx psd", "through Windows codecs when installed"),
                        ] {
                            ui.strong(name);
                            ui.label(exts);
                            ui.label(how);
                            ui.end_row();
                        }
                    });
                    ui.add_space(6.0);
                    if ui.button("   OK   ").clicked() || escape || enter {
                        close = true;
                    }
                });
            }
        }
        if close {
            self.dialog = Dialog::None;
        }
        if let Some(a) = action {
            a(self);
        }
    }

    pub(super) fn rename(&mut self, from: &Path, name: &str) {
        if name.is_empty() || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
            self.dialog = Dialog::Message("A file name can't contain any of the following characters:\n\\ / : * ? \" < > |".into());
            return;
        }
        let to = from.with_file_name(name);
        if to == from {
            return;
        }
        match std::fs::rename(from, &to) {
            Ok(()) => {
                for img in self.images.iter_mut() {
                    if img == from {
                        *img = to.clone();
                    }
                }
                if let Some(v) = self.cache.remove(from) {
                    self.cache.insert(to.clone(), v);
                }
                self.reload_listing(Some(to));
            }
            Err(e) => self.dialog = Dialog::Message(format!("Rename failed: {e}")),
        }
    }

}

fn heic_status() -> &'static str {
    if cfg!(windows) { "Windows HEIF + HEVC extensions" } else { "not available on this system" }
}

pub(super) fn ask(ctx: &egui::Context, title: &str, icon: Option<&'static egui::TextureHandle>, text: &str, buttons: &[&str], cancel: usize) -> Option<usize> {
    message_box(ctx, title, icon, text, None, buttons, cancel)
}

pub(super) fn block_rest(ctx: &egui::Context) {
    egui::Area::new(egui::Id::new("modal-blocker"))
        .order(egui::Order::Middle)
        .fixed_pos(Pos2::ZERO)
        .interactable(true)
        .show(ctx, |ui| {
            let screen = ui.ctx().screen_rect();
            ui.allocate_rect(screen, Sense::click_and_drag());
        });
}

pub(super) fn dragged_by(ctx: &egui::Context, title: &str) -> Vec2 {
    ctx.data(|d| d.get_temp::<Vec2>(egui::Id::new(("dialog-moved", title)))).unwrap_or(Vec2::ZERO)
}

pub(super) fn drag_title(ctx: &egui::Context, title: &str, grab: &egui::Response) {
    if grab.dragged() {
        let id = egui::Id::new(("dialog-moved", title));
        let half = ctx.screen_rect().size() / 2.0 - Vec2::splat(40.0);
        let moved = (dragged_by(ctx, title) + grab.drag_delta()).clamp(-half, half);
        ctx.data_mut(|d| d.insert_temp(id, moved));
    }
}

pub(super) fn dark_title(ctx: &egui::Context) -> Option<(Color32, Color32)> {
    (ctx.system_theme() == Some(egui::Theme::Dark)).then_some((Color32::from_rgb(32, 32, 32), Color32::WHITE))
}

pub(super) fn close_box(ui: &egui::Ui, r: Rect, id: egui::Id) -> bool {
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter();
    let ink = if resp.hovered() {
        let fill = if resp.is_pointer_button_down_on() { Color32::from_rgb(148, 20, 20) } else { Color32::from_rgb(196, 43, 28) };
        p.rect_filled(r, egui::CornerRadius { ne: 7, ..Default::default() }, fill);
        Color32::WHITE
    } else {
        dark_title(ui.ctx()).map(|(_, ink)| ink).unwrap_or(INK)
    };
    let c = r.center();
    for (a, b) in [(Vec2::new(-5.0, -5.0), Vec2::new(5.0, 5.0)), (Vec2::new(-5.0, 5.0), Vec2::new(5.0, -5.0))] {
        p.line_segment([c + a, c + b], Stroke::new(1.0_f32, ink));
    }
    resp.clicked()
}

pub(super) fn keep_on_top<R>(ctx: &egui::Context, shown: Option<egui::InnerResponse<R>>) {
    if let Some(r) = shown {
        ctx.move_to_top(r.response.layer_id);
    }
}

struct Field<'a> {
    value: &'a mut String,
    file_name: bool,
    note: Option<&'a str>,
}

fn message_box(ctx: &egui::Context, title: &str, icon: Option<&'static egui::TextureHandle>, text: &str, mut field: Option<Field<'_>>, buttons: &[&str], cancel: usize) -> Option<usize> {
    use egui::{CornerRadius, FontId, Modifiers};
    let n = buttons.len().max(1);
    let id = egui::Id::new(("message_box", title));
    let stored: Option<usize> = ctx.data(|d| d.get_temp(id));
    let first_frame = stored.is_none();
    let mut focus: usize = stored.unwrap_or(0).min(n - 1);
    let mut chosen = None;
    if first_frame {
    } else if field.is_some() {
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::Enter) {
                chosen = Some(0);
            }
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                chosen = Some(cancel);
            }
        });
    } else { ctx.input_mut(|i| {
        let back = i.consume_key(Modifiers::SHIFT, Key::Tab) || i.consume_key(Modifiers::NONE, Key::ArrowLeft) || i.consume_key(Modifiers::NONE, Key::ArrowUp);
        let next = i.consume_key(Modifiers::NONE, Key::Tab) || i.consume_key(Modifiers::NONE, Key::ArrowRight) || i.consume_key(Modifiers::NONE, Key::ArrowDown);
        if back {
            focus = (focus + n - 1) % n;
        } else if next {
            focus = (focus + 1) % n;
        }
        if i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Space) {
            chosen = Some(focus);
        }
        if i.consume_key(Modifiers::NONE, Key::Escape) {
            chosen = Some(cancel);
        }
        for (k, b) in buttons.iter().enumerate() {
            let key = b.chars().next().and_then(|c| Key::from_name(&c.to_ascii_uppercase().to_string()));
            if key.is_some_and(|key| i.consume_key(Modifiers::NONE, key)) {
                chosen = Some(k);
            }
        }
    }); }
    let width = 440.0_f32;
    let shown = egui::Window::new(title)
        .id(id.with("window"))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .pivot(Align2::CENTER_CENTER)
        .movable(false)
        .current_pos(ctx.screen_rect().center() + dragged_by(ctx, title))
        .frame(
            egui::Frame::new()
                .fill(Color32::WHITE)
                .stroke(Stroke::new(1.0_f32, Color32::from_gray(172)))
                .corner_radius(CornerRadius::same(7))
                .shadow(egui::Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(70) }),
        )
        .show(ctx, |ui| {
            let font = FontId::proportional(13.5);
            let icon_w = if icon.is_some() { 32.0 + 18.0 } else { 0.0 };
            let galley = ui.painter().layout(text.to_string(), font.clone(), INK, width - 48.0 - icon_w);
            let (title_h, foot_h) = (32.0, 52.0);
            let note = field.as_ref().and_then(|f| f.note).map(|n| ui.painter().layout(n.to_string(), FontId::proportional(12.5), MUTED, width - 48.0 - icon_w));
            let note_h = note.as_ref().map_or(0.0, |g| g.size().y + 6.0);
            let body_h = if field.is_some() { 22.0 + galley.size().y + 8.0 + 28.0 + note_h + 22.0 } else { galley.size().y.max(32.0) + 44.0 };
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, title_h + body_h + foot_h), Sense::hover());
            let p = ui.painter().clone();
            let grab = ui.interact(Rect::from_min_size(rect.min, Vec2::new(width - 46.0, title_h)), id.with("grab"), Sense::drag());
            drag_title(ctx, title, &grab);

            let title_ink = match dark_title(ctx) {
                Some((bar, ink)) => {
                    p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(width, title_h)), CornerRadius { nw: 7, ne: 7, ..Default::default() }, bar);
                    ink
                }
                None => INK,
            };
            p.text(Pos2::new(rect.left() + 14.0, rect.top() + title_h / 2.0), Align2::LEFT_CENTER, title, FontId::proportional(13.0), title_ink);
            let close = Rect::from_min_size(Pos2::new(rect.right() - 46.0, rect.top()), Vec2::new(46.0, title_h));
            if close_box(ui, close, id.with("close")) {
                chosen = Some(cancel);
            }

            let body = Rect::from_min_size(rect.min + Vec2::new(0.0, title_h), Vec2::new(width, body_h));
            let mut x = body.left() + 24.0;
            if let Some(tex) = icon {
                let ppp = ctx.pixels_per_point();
                let min = ((Pos2::new(x, body.center().y - 16.0)) * ppp).round() / ppp;
                p.image(tex.id(), Rect::from_min_size(min, Vec2::splat(32.0)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                x += icon_w;
            }
            let text_h = galley.size().y;
            if let Some(Field { value, file_name, .. }) = field.as_mut() {
                let file_name = *file_name;
                let top = body.top() + 22.0;
                p.galley(Pos2::new(x, top), galley, INK);
                let fr = Rect::from_min_size(Pos2::new(x, top + text_h + 8.0), Vec2::new(body.right() - 24.0 - x, 28.0));
                p.rect_filled(fr, 4.0, Color32::WHITE);
                p.rect_stroke(fr, 4.0, Stroke::new(1.0_f32, Color32::from_gray(200)), egui::StrokeKind::Inside);
                let fid = id.with("field");
                let edit = egui::TextEdit::singleline(&mut **value).id(fid).font(font.clone()).text_color(LIST_INK).frame(false).margin(egui::Margin::symmetric(6, 4)).desired_width(fr.width() - 12.0);
                let resp = ui.put(fr, edit);
                if resp.has_focus() {
                    p.line_segment([Pos2::new(fr.left() + 2.0, fr.bottom() - 1.0), Pos2::new(fr.right() - 2.0, fr.bottom() - 1.0)], Stroke::new(2.0_f32, ACCENT));
                }
                if let Some(note) = note {
                    p.galley(Pos2::new(x, fr.bottom() + 6.0), note, MUTED);
                }
                let started = id.with("started");
                if !ui.data(|d| d.get_temp::<bool>(started).unwrap_or(false)) {
                    ui.data_mut(|d| d.insert_temp(started, true));
                    resp.request_focus();
                    let chars = value.chars().count();
                    let stem = if file_name { value.rfind('.').filter(|&p| p > 0).map(|p| value[..p].chars().count()).unwrap_or(chars) } else { chars };
                    let mut state = egui::TextEdit::load_state(ui.ctx(), fid).unwrap_or_default();
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(stem))));
                    state.store(ui.ctx(), fid);
                }
            } else {
                p.galley(Pos2::new(x, body.center().y - text_h / 2.0), galley, INK);
            }

            let foot = Rect::from_min_max(Pos2::new(rect.left(), body.bottom()), rect.max);
            p.rect_filled(foot, CornerRadius { sw: 7, se: 7, ..Default::default() }, Color32::from_gray(243));
            p.line_segment([foot.left_top(), foot.right_top()], Stroke::new(1.0_f32, Color32::from_gray(229)));
            let (bw, bh, gap) = (104.0, 30.0, 10.0);
            let mut bx = foot.right() - 16.0 - n as f32 * bw - (n as f32 - 1.0) * gap;
            for (k, label) in buttons.iter().enumerate() {
                let r = Rect::from_min_size(Pos2::new(bx, foot.center().y - bh / 2.0), Vec2::new(bw, bh));
                let resp = ui.interact(r, id.with(("button", k)), Sense::click());
                let down = resp.is_pointer_button_down_on();
                let fill = if down { Color32::from_gray(238) } else if resp.hovered() { Color32::from_gray(246) } else { Color32::from_gray(253) };
                p.rect_filled(r, 4.0, fill);
                if k == focus {
                    p.rect_stroke(r, 4.0, Stroke::new(2.0_f32, ACCENT), egui::StrokeKind::Inside);
                } else {
                    p.rect_stroke(r, 4.0, Stroke::new(1.0_f32, Color32::from_gray(208)), egui::StrokeKind::Inside);
                }
                p.text(r.center(), Align2::CENTER_CENTER, *label, font.clone(), if down { Color32::from_gray(96) } else { INK });
                if resp.clicked() {
                    chosen = Some(k);
                }
                bx += bw + gap;
            }
        });
    keep_on_top(ctx, shown);
    if chosen.is_some() {
        ctx.data_mut(|d| {
            d.remove::<usize>(id);
            d.remove::<bool>(id.with("started"));
            d.remove::<Vec2>(egui::Id::new(("dialog-moved", title)));
        });
    } else {
        ctx.data_mut(|d| d.insert_temp(id, focus));
    }
    chosen
}

fn modal(ctx: &egui::Context, title: &str, center: Pos2, body: impl FnOnce(&mut egui::Ui)) {
    let shown = egui::Window::new(title)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(center)
        .frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin::same(4)))
        .show(ctx, |ui| {
            ui.set_min_width(300.0);
            let top = ui.max_rect().min;
            let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
            ui.painter().rect_filled(bar, 0.0, TITLE);
            for dx in [4.0, 4.4] {
                ui.painter().text(Pos2::new(bar.left() + dx + 2.0, bar.center().y), Align2::LEFT_CENTER, title, egui::FontId::proportional(12.5), INK);
            }
            ui.add_space(6.0);
            egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 2)).show(ui, body);
            ui.add_space(6.0);
            let outer = Rect::from_min_max(top, ui.min_rect().max).expand(4.0);
            bevel(ui.painter(), outer, false);
        });
    keep_on_top(ctx, shown);
}
