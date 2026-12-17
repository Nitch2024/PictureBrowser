
use super::*;
use crate::imgedit::Action;
use egui::{Align2, FontId, Key, Sense};
use std::time::Duration;

impl App {
    pub(super) fn viewer(&mut self, ctx: &egui::Context) {
        let avail_guess = ctx.screen_rect().size() - Vec2::new(0.0, if self.fullscreen { 0.0 } else { 80.0 });
        self.viewer_keys(ctx, avail_guess);
        if self.mode == Mode::Pdf {
            ctx.request_repaint();
            return;
        }

        let delays: Vec<u32> = self.current_image().map(|img| img.frames.iter().map(|f| f.1).collect()).unwrap_or_default();
        if delays.len() > 1 && !self.settings.no_gif_animation {
            let n = delays.len();
            if self.frame_since.elapsed() >= Duration::from_millis(delays[self.frame % n] as u64) {
                self.frame = (self.frame + 1) % n;
                self.frame_since = Instant::now();
            }
            ctx.request_repaint_after(Duration::from_millis(delays[self.frame % n] as u64).saturating_sub(self.frame_since.elapsed()));
        }
        let tex = self.current_image().map(|img| img.frames[self.frame % img.frames.len()].0.id());

        self.viewer_chrome(ctx, avail_guess);
        let bg = if self.fullscreen { Color32::BLACK } else { FACE };
        let text_color = if self.fullscreen { Color32::WHITE } else { INK };
        egui::CentralPanel::default().frame(egui::Frame::new().fill(bg)).show(ctx, |ui| {
            let area = ui.available_rect_before_wrap();
            let resp = ui.allocate_rect(area, Sense::click_and_drag());
            let painter = ui.painter_at(area);
            let path = self.images.get(self.current).cloned();
            let mut picture: Option<(Rect, Vec2)> = None;
            if let (Some(tex), Some(img_size)) = (tex, self.current_image().map(|i| i.size)) {
                let scale = self.effective_scale(area.size());
                let size = img_size * scale;
                let max_pan = ((size - area.size()) / 2.0).max(Vec2::ZERO);
                self.pan = self.pan.clamp(-max_pan, max_pan);
                let rect = Rect::from_center_size(area.center() + self.pan, size);
                let shown = match (&self.dialog, &self.adjust_preview) {
                    (Dialog::AdjustImage { .. }, Some(t)) => t.id(),
                    _ => tex,
                };
                painter.image(shown, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                picture = Some((rect, img_size));
            } else if let Some(err) = path.as_ref().and_then(|p| self.errors.get(p)) {
                painter.text(area.center(), Align2::CENTER_CENTER, format!("The specified image could not be read.\n\n{err}"), FontId::proportional(13.0), text_color);
            } else {
                painter.text(area.center(), Align2::CENTER_CENTER, "Loading...", FontId::proportional(13.0), text_color);
            }
            if let (true, Some((r, pixels))) = (self.crop_mode, picture) {
                let frac = |p: Pos2| Pos2::new(((p.x - r.left()) / r.width()).clamp(0.0, 1.0), ((p.y - r.top()) / r.height()).clamp(0.0, 1.0));
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                }
                if resp.drag_started() {
                    self.crop_from = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()).map(frac);
                }
                if resp.dragged() {
                    if let (Some(a), Some(p)) = (self.crop_from, resp.interact_pointer_pos()) {
                        self.crop_sel = Some(Rect::from_two_pos(a, frac(p)));
                    }
                }
                if let Some(sel) = self.crop_sel {
                    let s = Rect::from_min_max(r.min + sel.min.to_vec2() * r.size(), r.min + sel.max.to_vec2() * r.size());
                    let shade = Color32::from_black_alpha(110);
                    for part in [
                        Rect::from_min_max(r.min, Pos2::new(r.right(), s.top())),
                        Rect::from_min_max(Pos2::new(r.left(), s.bottom()), r.max),
                        Rect::from_min_max(Pos2::new(r.left(), s.top()), Pos2::new(s.left(), s.bottom())),
                        Rect::from_min_max(Pos2::new(s.right(), s.top()), Pos2::new(r.right(), s.bottom())),
                    ] {
                        painter.rect_filled(part, 0.0, shade);
                    }
                    painter.rect_stroke(s, 0.0, Stroke::new(2.0_f32, ACCENT), egui::StrokeKind::Outside);
                    painter.rect_stroke(s, 0.0, Stroke::new(1.0_f32, Color32::WHITE), egui::StrokeKind::Inside);
                    let (w, h) = ((sel.width() * pixels.x).round(), (sel.height() * pixels.y).round());
                    let label = format!("{w} x {h}");
                    let at = Pos2::new(s.left() + 4.0, s.top() - 4.0);
                    let g = painter.layout_no_wrap(label, FontId::proportional(12.0), Color32::WHITE);
                    let bg = Rect::from_min_size(Pos2::new(at.x - 3.0, at.y - g.size().y - 2.0), g.size() + Vec2::new(6.0, 4.0));
                    painter.rect_filled(bg, 3.0, ACCENT);
                    painter.galley(Pos2::new(at.x, at.y - g.size().y), g, Color32::WHITE);
                }
            } else if resp.dragged() {
                self.pan += resp.drag_delta();
            }
            if self.fullscreen && self.settings.hide_cursor_full && resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            }
            if resp.double_clicked() && !self.crop_mode {
                self.back_to_browser();
            }
            if resp.hovered() {
                let (scroll, ctrl) = ui.input(|i| (i.raw_scroll_delta.y, i.modifiers.command));
                if scroll != 0.0 {
                    if ctrl {
                        self.zoom_step(scroll > 0.0, area.size());
                    } else {
                        self.step(if scroll > 0.0 { -1 } else { 1 });
                    }
                }
            }
            resp.context_menu(|ui| {
                if ui.button("Next file").clicked() { self.step(1); ui.close_menu(); }
                if ui.button("Previous file").clicked() { self.step(-1); ui.close_menu(); }
                ui.separator();
                if ui.button("Full-screen").clicked() { self.fullscreen ^= true; ui.close_menu(); }
                if let Some(path) = path.as_deref() {
                    if cfg!(windows) && ui.button(self.edit_menu_label()).clicked() {
                        ui.close_menu();
                        self.open_in_editor(path);
                    }
                    self.quick_save_menu(ui, path);
                }
                if ui.button("Copy image").clicked() { self.copy_current(ui.ctx()); ui.close_menu(); }
                if ui.button("Browse").clicked() { self.back_to_browser(); ui.close_menu(); }
            });
        });
        if self.mode == Mode::Pdf {
            ctx.request_repaint();
            return;
        }
        let is_full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        if is_full != self.fullscreen {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        }
    }

    fn viewer_keys(&mut self, ctx: &egui::Context, avail: Vec2) {
        if ctx.wants_keyboard_input() || !matches!(self.dialog, Dialog::None) {
            return;
        }
        let (ctrl, shift, alt) = ctx.input(|i| (i.modifiers.command, i.modifiers.shift, i.modifiers.alt));
        let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
        if ctrl && shift {
            if pressed(Key::T) { self.settings.viewer_toolbar ^= true; }
            if pressed(Key::B) { self.settings.viewer_status ^= true; }
            if pressed(Key::Q) { self.close_all_viewers(); }
            if pressed(Key::L) { self.edit_apply(ctx, Action::RotateLeft); }
            if pressed(Key::R) { self.edit_apply(ctx, Action::RotateRight); }
            if pressed(Key::V) { self.edit_apply(ctx, Action::FlipVertical); }
            if pressed(Key::H) { self.edit_apply(ctx, Action::FlipHorizontal); }
            return;
        }
        if self.crop_mode {
            if pressed(Key::Enter) { self.apply_crop(ctx); return; }
            if pressed(Key::Escape) { self.crop_mode = false; self.crop_sel = None; return; }
        }
        if shift && !ctrl && !alt {
            if pressed(Key::X) { self.crop_button(ctx); }
            if pressed(Key::S) { self.open_resize(); }
            if pressed(Key::U) { self.open_adjust(); }
        }
        if ctrl {
            if pressed(Key::Z) { self.edit_undo(ctx); }
            if pressed(Key::F) { self.fullscreen ^= true; }
            if pressed(Key::Slash) { self.zoom_lock ^= true; }
            if pressed(Key::Minus) { self.settings.auto_shrink ^= true; }
            if pressed(Key::Plus) || pressed(Key::Equals) { self.settings.auto_zoom ^= true; }
            if pressed(Key::Q) { self.back_to_browser(); }
            if pressed(Key::C) { self.copy_current(ctx); }
            if pressed(Key::O) { self.open_options(); }
            if pressed(Key::S) {
                if self.edit.as_ref().is_some_and(|e| e.modified) { self.save_edit(); } else { self.open_convert(); }
            }
            if pressed(Key::P) { self.print_images(); }
            if pressed(Key::D) { self.open_describe(); }
            if pressed(Key::V) { self.paste_files(); }
            return;
        }
        if alt {
            if pressed(Key::X) { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
            if pressed(Key::C) { self.copy_move_to(false); }
            if pressed(Key::M) { self.copy_move_to(true); }
            return;
        }
        if pressed(Key::Insert) { self.open_file_dialog(); }
        if shift {
            let f = self.frame as isize;
            if pressed(Key::PageDown) { self.go_page(f + 1); }
            if pressed(Key::PageUp) { self.go_page(f - 1); }
            if pressed(Key::Home) { self.go_page(0); }
            if pressed(Key::End) { self.go_page(self.page_count() as isize - 1); }
            if pressed(Key::PageDown) || pressed(Key::PageUp) || pressed(Key::Home) || pressed(Key::End) { return; }
        }
        if pressed(Key::PageDown) || pressed(Key::Space) { self.step(1); }
        if pressed(Key::PageUp) || pressed(Key::Backspace) { self.step(-1); }
        if pressed(Key::Home) { self.current = 0; self.show_current(); }
        if pressed(Key::End) { self.current = self.images.len().saturating_sub(1); self.show_current(); }
        if pressed(Key::Escape) {
            if self.fullscreen { self.fullscreen = false; } else { self.back_to_browser(); }
        }
        if pressed(Key::Enter) { self.back_to_browser(); }
        if pressed(Key::F5) { self.reload_current(); }
        if pressed(Key::F1) { self.dialog = Dialog::Help; }
        if pressed(Key::F2) { self.open_rename(); }
        if pressed(Key::Delete) { self.open_delete(); }
        let typed: Vec<String> = ctx.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Text(t) = e { Some(t.clone()) } else { None }).collect());
        for t in typed {
            match t.as_str() {
                "+" | "=" => self.zoom_step(true, avail),
                "-" => self.zoom_step(false, avail),
                "*" => self.zoom = Zoom::Fit,
                "/" => self.zoom = Zoom::Scale(1.0),
                _ => {}
            }
        }
        let step = 40.0;
        if shift {
            if pressed(Key::ArrowLeft) { self.pan.x += step; }
            if pressed(Key::ArrowRight) { self.pan.x -= step; }
        } else {
            if pressed(Key::ArrowLeft) { self.step(-1); }
            if pressed(Key::ArrowRight) { self.step(1); }
        }
        if pressed(Key::ArrowUp) { self.pan.y += step; }
        if pressed(Key::ArrowDown) { self.pan.y -= step; }
    }

    fn copy_current(&self, ctx: &egui::Context) {
        if let Some(p) = self.images.get(self.current) {
            if let Ok(d) = decode::decode_full(p) {
                if let Some((img, _)) = d.frames.first() {
                    ctx.copy_image(to_color_image(img));
                }
            }
        }
    }

    pub(super) fn viewer_chrome(&mut self, ctx: &egui::Context, avail_guess: Vec2) {
        if !self.fullscreen {
            if self.settings.viewer_menu {
                egui::TopBottomPanel::top("vmenu").frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin::symmetric(2, 1))).show(ctx, |ui| {
                    bar_background(ui);
                    egui::menu::bar(ui, |ui| {
                        menu_look(ui, false);
                        self.viewer_menu(ui, ctx, avail_guess);
                    });
                });
            }
            if self.settings.viewer_toolbar {
                egui::TopBottomPanel::top("vtool").frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin::symmetric(3, 2))).show(ctx, |ui| self.viewer_toolbar(ui, avail_guess));
            }
            if self.settings.viewer_status {
                egui::TopBottomPanel::bottom("vstatus").frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin::symmetric(2, 2))).show(ctx, |ui| self.viewer_status(ui, avail_guess));
            }
        }
    }

    fn viewer_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, avail: Vec2) {
        if self.mode == Mode::Pdf { self.pdf_menu(ui, ctx); return; }
        let item = |ui: &mut egui::Ui, text: &str, key: &str| ui.add(egui::Button::new(text).shortcut_text(key)).clicked();
        let has_image = self.images.get(self.current).is_some();
        classic_menu(ui, "File", |ui| {
            if item(ui, "Open...", "Insert") { ui.close_menu(); self.open_file_dialog(); }
            if item(ui, "Close", "Ctrl+Q") { self.back_to_browser(); ui.close_menu(); }
            if item(ui, "Close all", "Ctrl+Shift+Q") { self.close_all_viewers(); ui.close_menu(); }
            if item(ui, "Browse...", "Enter") { self.back_to_browser(); ui.close_menu(); }
            ui.separator();
            if item(ui, "Print setup...", "") { self.print_setup(); ui.close_menu(); }
            if ui.add_enabled(has_image, egui::Button::new("Print...").shortcut_text("Ctrl+P")).on_disabled_hover_text("No image to print").clicked() {
                self.print_images();
                ui.close_menu();
            }
            ui.separator();
            if item(ui, "Exit", "Alt+X") { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
        });
        classic_menu(ui, "Edit", |ui| {
            let pick = |ui: &mut egui::Ui, text: &str, key: &str| ui.add_enabled(has_image, egui::Button::new(text).shortcut_text(key)).clicked();
            let edited = self.edit.as_ref().is_some_and(|e| e.modified && self.images.get(self.current) == Some(&e.path));
            if ui.add_enabled(edited, egui::Button::new("Undo").shortcut_text("Ctrl+Z")).clicked() { self.edit_undo(ctx); ui.close_menu(); }
            if ui.add_enabled(edited, egui::Button::new("Save").shortcut_text("Ctrl+S")).clicked() { self.save_edit(); ui.close_menu(); }
            ui.separator();
            if pick(ui, "Rotate 90° left", "Ctrl+Shift+L") { self.edit_apply(ctx, Action::RotateLeft); ui.close_menu(); }
            if pick(ui, "Rotate 90° right", "Ctrl+Shift+R") { self.edit_apply(ctx, Action::RotateRight); ui.close_menu(); }
            if pick(ui, "Flip vertical", "Ctrl+Shift+V") { self.edit_apply(ctx, Action::FlipVertical); ui.close_menu(); }
            if pick(ui, "Flip horizontal", "Ctrl+Shift+H") { self.edit_apply(ctx, Action::FlipHorizontal); ui.close_menu(); }
            if pick(ui, "Crop", "Shift+X") { self.crop_button(ctx); ui.close_menu(); }
            if pick(ui, "Resize...", "Shift+S") { self.open_resize(); ui.close_menu(); }
            if pick(ui, "Adjust...", "Shift+U") { self.open_adjust(); ui.close_menu(); }
            ui.separator();
            if pick(ui, "Copy to...", "Alt+C") { ui.close_menu(); self.copy_move_to(false); }
            if pick(ui, "Move to...", "Alt+M") { ui.close_menu(); self.copy_move_to(true); }
            ui.separator();
            if pick(ui, "Copy image", "Ctrl+C") { self.copy_current(ctx); ui.close_menu(); }
            if item(ui, "Paste files", "Ctrl+V") { self.paste_files(); ui.close_menu(); }
            if pick(ui, "Delete", "DEL") { self.open_delete(); ui.close_menu(); }
            ui.separator();
            if pick(ui, "Rename", "F2") { self.open_rename(); ui.close_menu(); }
            if pick(ui, "Describe...", "Ctrl+D") { self.open_describe(); ui.close_menu(); }
        });
        classic_menu(ui, "View", |ui| {
            if check_item(ui, "Toolbar", "Ctrl+Shift+T", self.settings.viewer_toolbar) { self.settings.viewer_toolbar ^= true; }
            if check_item(ui, "Status Bar", "Ctrl+Shift+B", self.settings.viewer_status) { self.settings.viewer_status ^= true; }
            ui.separator();
            let pages = self.page_count();
            let frame = self.frame as isize;
            ui.add_enabled_ui(pages > 1, |ui| {
                classic_menu(ui, "Page", |ui| {
                    if item(ui, "Next", "Shift+PageDn") { self.go_page(frame + 1); ui.close_menu(); }
                    if item(ui, "Previous", "Shift+PageUp") { self.go_page(frame - 1); ui.close_menu(); }
                    if item(ui, "First", "Shift+Home") { self.go_page(0); ui.close_menu(); }
                    if item(ui, "Last", "Shift+End") { self.go_page(pages as isize - 1); ui.close_menu(); }
                });
            });
            classic_menu(ui, "Image", |ui| {
                if item(ui, "Next", "Right / PageDn") { self.step(1); ui.close_menu(); }
                if item(ui, "Previous", "Left / PageUp") { self.step(-1); ui.close_menu(); }
                if item(ui, "First", "Home") { self.current = 0; self.show_current(); ui.close_menu(); }
                if item(ui, "Last", "End") { self.current = self.images.len().saturating_sub(1); self.show_current(); ui.close_menu(); }
            });
            ui.separator();
            classic_menu(ui, "Zoom", |ui| {
                if item(ui, "More", "NUMPAD +") { self.zoom_step(true, avail); ui.close_menu(); }
                if item(ui, "Less", "NUMPAD -") { self.zoom_step(false, avail); ui.close_menu(); }
                ui.separator();
                if item(ui, "Best Fit", "NUMPAD *") { self.zoom = Zoom::Fit; ui.close_menu(); }
                if item(ui, "Actual Size", "NUMPAD /") { self.zoom = Zoom::Scale(1.0); ui.close_menu(); }
            });
            if check_item(ui, "Full-screen", "Ctrl+F", self.fullscreen) { self.fullscreen ^= true; ui.close_menu(); }
            if check_item(ui, "Auto-shrink to fit", "Ctrl+Numpad -", self.settings.auto_shrink) { self.settings.auto_shrink ^= true; }
            if check_item(ui, "Auto-enlarge to fit", "Ctrl+Numpad +", self.settings.auto_zoom) { self.settings.auto_zoom ^= true; }
            ui.separator();
            if item(ui, "Reload", "F5") { self.reload_current(); ui.close_menu(); }
        });
        classic_menu(ui, "Tools", |ui| {
            if item(ui, "Batch Convert...", "") { self.open_convert(); ui.close_menu(); }
            ui.separator();
            if item(ui, "Options...", "Ctrl+O") { self.open_options(); ui.close_menu(); }
        });
        self.help_menu(ui);
    }

    fn viewer_toolbar(&mut self, ui: &mut egui::Ui, avail: Vec2) {
        if self.mode == Mode::Pdf { self.pdf_toolbar(ui); return; }
        bar_background(ui);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if tool_button(ui, "📁", "Browse", "Switch to Browser mode (Enter)", false) { self.back_to_browser(); }
            tool_separator(ui);
            if tool_button(ui, "⏪", "Previous File", "Show previous file (PageUp)", false) { self.step(-1); }
            if tool_button(ui, "⏩", "Next File", "Show next file (PageDn)", false) { self.step(1); }
            if self.page_count() > 1 {
                let f = self.frame as isize;
                if tool_button(ui, "⇞", "Previous page in document", "Show previous page of a multi-page image", false) { self.go_page(f - 1); }
                if tool_button(ui, "⇟", "Next page in document", "Show next page of a multi-page image", false) { self.go_page(f + 1); }
            }
            tool_separator(ui);
            if tool_button(ui, "🔍", "Zoom In", "Increase magnification (NUMPAD +)", false) { self.zoom_step(true, avail); }
            if tool_button(ui, "🔎", "Zoom Out", "Decrease magnification (NUMPAD -)", false) { self.zoom_step(false, avail); }
            if tool_button(ui, "⬚", "Best Fit", "Magnify image to fit screen or window (NUMPAD *)", self.zoom == Zoom::Fit) { self.zoom = Zoom::Fit; }
            if tool_button(ui, "1:1", "Actual Size", "Show image at 100% magnification (NUMPAD /)", self.zoom == Zoom::Scale(1.0)) { self.zoom = Zoom::Scale(1.0); }
            if tool_button(ui, "⛶", "Full-screen", "Toggle full-screen mode (Ctrl+F)", self.fullscreen) { self.fullscreen ^= true; }
            tool_separator(ui);
            let ctx = ui.ctx().clone();
            if tool_button(ui, "⟲", "Rotate Left", "Rotate 90° to the left (Ctrl+Shift+L)", false) { self.edit_apply(&ctx, Action::RotateLeft); }
            if tool_button(ui, "⟳", "Rotate Right", "Rotate 90° to the right (Ctrl+Shift+R)", false) { self.edit_apply(&ctx, Action::RotateRight); }
            if tool_button(ui, "flip_v", "Flip Vertical", "Turn the image upside down (Ctrl+Shift+V)", false) { self.edit_apply(&ctx, Action::FlipVertical); }
            if tool_button(ui, "flip_h", "Flip Horizontal", "Mirror the image left to right (Ctrl+Shift+H)", false) { self.edit_apply(&ctx, Action::FlipHorizontal); }
            tool_separator(ui);
            if tool_button(ui, "crop", "Crop", "Drag a frame on the image, then press Crop again or Enter (Shift+X)", self.crop_mode) { self.crop_button(&ctx); }
            if tool_button(ui, "resize", "Resize", "Change the size of the image (Shift+S)", false) { self.open_resize(); }
            if tool_button(ui, "adjust", "Adjust", "Brightness, contrast, gamma and saturation (Shift+U)", false) { self.open_adjust(); }
            tool_separator(ui);
            if tool_button(ui, "↻", "Reload", "Reopen image (F5)", false) { self.reload_current(); }
            if tool_button(ui, "🖶", "Print", "Print image (Ctrl+P)", false) { self.print_images(); }
            if tool_button(ui, "✖", "Delete", "Delete image (DEL)", false) { self.open_delete(); }
            tool_separator(ui);
            if tool_button(ui, "⚙", "Options", "Customize by changing software options (Ctrl+O)", false) { self.open_options(); }
            if tool_button(ui, "?", "Help", "Display on-line help table of contents (F1)", false) { self.dialog = Dialog::Help; }
        });
    }

    fn viewer_status(&mut self, ui: &mut egui::Ui, avail: Vec2) {
        if self.mode == Mode::Pdf { self.pdf_status(ui); return; }
        let full = self.settings.full_path;
        let mut name = self.images.get(self.current).map(|p| if full { p.display().to_string() } else { files::display_name(p) }).unwrap_or_default();
        if self.edit.as_ref().is_some_and(|e| e.modified && self.images.get(self.current) == Some(&e.path)) {
            name.push_str(" (modified)");
        }
        if self.crop_mode {
            name = "Crop: drag a frame on the image, then press Enter or Crop again; Esc cancels".into();
        }
        let index = format!("{}/{}", self.current + 1, self.images.len());
        let parts = match self.current_image() {
            Some(img) => {
                let mut props = img.props.clone();
                if img.frames.len() > 1 {
                    props.push_str(&format!(" [{} frames]", img.frames.len()));
                }
                let pct = (self.effective_scale(avail) * 100.0).round() as i32;
                [index, props, format!("{pct}%"), format!("Loaded in {:.1} s", img.secs), format!("{name}   ({} · {})", img.format.name(), img.decoder)]
            }
            None => [index, String::new(), String::new(), "Loading...".into(), name],
        };
        status_bar(ui, &parts, &[60.0, 160.0, 55.0, 100.0]);
    }
}
