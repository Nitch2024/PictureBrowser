
use super::*;
use crate::settings::{Settings, ViewMode, COLUMN_NAMES};
use egui::{Align, Align2, FontId, Key, Sense};
use std::time::Duration;

const ROW_H: f32 = 17.0;
const NAME_FONT: f32 = 12.5;


struct Clicks {
    clicked: Option<(usize, bool, bool)>,
    double: Option<usize>,
    mods: egui::Modifiers,
}

impl App {
    fn browser_keys(&mut self, ctx: &egui::Context) {
        if self.pending_tab.take().is_some() && matches!(self.dialog, Dialog::None) {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            if self.tree_focus || !self.settings.show_tree {
                self.tree_focus = false;
                if self.focus.is_none() && !self.entries.is_empty() {
                    self.set_focus(0, false, false);
                }
                self.scroll_to_focus = true;
            } else {
                self.tree_focus = true;
                self.tree_scroll = true;
            }
            return;
        }
        if ctx.wants_keyboard_input() || !matches!(self.dialog, Dialog::None) {
            return;
        }
        let (ctrl, shift, alt) = ctx.input(|i| (i.modifiers.command, i.modifiers.shift, i.modifiers.alt));
        let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
        let n = self.entries.len();
        for (k, mode) in [(Key::F8, ViewMode::Thumbnails), (Key::F9, ViewMode::LargeIcons), (Key::F10, ViewMode::SmallIcons), (Key::F11, ViewMode::List), (Key::F12, ViewMode::Details)] {
            if pressed(k) {
                self.settings.view = mode;
                self.scroll_to_focus = true;
            }
        }
        if ctrl && shift {
            if pressed(Key::T) { self.settings.show_toolbar ^= true; }
            if pressed(Key::B) { self.settings.show_status ^= true; }
            if pressed(Key::D) { self.settings.show_pathbox ^= true; }
            if pressed(Key::F) { self.settings.show_tree ^= true; }
            if pressed(Key::P) { self.settings.show_preview ^= true; }
            if pressed(Key::Q) { self.settings.show_shortcuts ^= true; }
            if pressed(Key::C) {
                if let Some(p) = self.target_images().into_iter().next() { self.copy_image_of(ctx, &p); }
            }
            for (k, pos) in [(Key::ArrowLeft, PreviewPos::Left), (Key::ArrowDown, PreviewPos::Middle), (Key::ArrowRight, PreviewPos::Right)] {
                if pressed(k) { self.settings.preview_pos = pos; self.settings.show_preview = true; }
            }
            return;
        }
        if ctrl {
            if pressed(Key::A) { self.selected = (0..n).collect(); }
            if pressed(Key::H) { self.settings.show_hidden ^= true; self.reload_listing(self.focused_path()); }
            if pressed(Key::I) { self.settings.images_only ^= true; self.reload_listing(self.focused_path()); }
            if pressed(Key::O) { self.open_options(); }
            if pressed(Key::F) { self.open_convert(); }
            if pressed(Key::X) { self.clip_files(true); }
            if pressed(Key::C) { self.clip_files(false); }
            if pressed(Key::V) { self.paste_files(); }
            if pressed(Key::D) { self.open_describe(); }
            if pressed(Key::P) && !self.printable_images().is_empty() { self.print_images(); }
            for (k, col) in [(Key::Num2, 1), (Key::Num3, 2), (Key::Num4, 3), (Key::Num5, 4), (Key::Num6, 5)] {
                if pressed(k) { self.settings.columns_shown[col] ^= true; }
            }
            return;
        }
        if alt {
            if pressed(Key::X) { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
            if pressed(Key::C) { self.copy_move_to(false); }
            if pressed(Key::M) { self.copy_move_to(true); }
            return;
        }
        if shift && pressed(Key::F5) {
            self.rebuild_thumbnails();
        } else if pressed(Key::F5) {
            self.reload_listing(self.focused_path());
        }
        if pressed(Key::F1) { self.dialog = Dialog::Help; }
        if pressed(Key::F2) { self.open_rename(); }
        if pressed(Key::Delete) { self.open_delete(); }
        if pressed(Key::Backspace) { self.go_up(); }
        if self.tree_focus {
            return;
        }
        if pressed(Key::Enter) {
            if let Some(i) = self.focus { self.activate(i); }
            return;
        }
        for (k, by) in [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6].into_iter().zip(SortBy::ALL) {
            if pressed(k) { self.settings.sort_by = by; self.resort(); }
        }
        if pressed(Key::Plus) || pressed(Key::Equals) { self.settings.sort_reverse = false; self.resort(); }
        if pressed(Key::Minus) { self.settings.sort_reverse = true; self.resort(); }
        if n == 0 {
            return;
        }
        let cur = self.focus.unwrap_or(0) as isize;
        let (down, across) = match self.settings.view {
            ViewMode::List => (1, self.list_rows.max(1) as isize),
            ViewMode::Details => (1, 0),
            _ => (self.grid_columns.max(1) as isize, 1),
        };
        let mut target = None;
        if pressed(Key::ArrowDown) { target = Some(cur + down); }
        if pressed(Key::ArrowUp) { target = Some(cur - down); }
        if across > 0 && pressed(Key::ArrowRight) { target = Some(cur + across); }
        if across > 0 && pressed(Key::ArrowLeft) { target = Some(cur - across); }
        if pressed(Key::Home) { target = Some(0); }
        if pressed(Key::End) { target = Some(n as isize - 1); }
        if pressed(Key::PageDown) { target = Some(cur + 10 * down); }
        if pressed(Key::PageUp) { target = Some(cur - 10 * down); }
        if let Some(t) = target {
            self.set_focus(t.clamp(0, n as isize - 1) as usize, false, shift);
        }
    }

    pub(super) fn browser(&mut self, ctx: &egui::Context) {
        self.browser_keys(ctx);

        if self.settings.show_menu {
            egui::TopBottomPanel::top("menu").frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin::symmetric(2, 1))).show(ctx, |ui| {
                bar_background(ui);
                egui::menu::bar(ui, |ui| {
                    menu_look(ui, false);
                    self.browser_menu(ui, ctx);
                });
            });
        }
        if self.settings.show_toolbar {
            egui::TopBottomPanel::top("toolbar").frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin::symmetric(3, 2))).show(ctx, |ui| self.browser_toolbar(ui));
        }
        if self.settings.show_pathbox {
            egui::TopBottomPanel::top("pathbox").frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin::symmetric(3, 2))).show(ctx, |ui| self.path_box(ui));
        }
        if self.settings.show_status {
            egui::TopBottomPanel::bottom("status").frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin::symmetric(2, 2))).show(ctx, |ui| self.browser_status(ui));
        }
        self.poll_folder(ctx);
        let pos = self.settings.preview_pos;
        let show_preview = self.settings.show_preview && !(self.settings.hide_preview_in_thumbs && self.settings.view == ViewMode::Thumbnails);
        let frame = egui::Frame::new().fill(FACE).inner_margin(egui::Margin::same(2));
        if self.settings.show_shortcuts || (show_preview && pos == PreviewPos::Right) {
            let resp = egui::SidePanel::right("right")
                .resizable(true)
                .default_width(self.settings.preview_width)
                .width_range(100.0..=800.0)
                .frame(frame)
                .show(ctx, |ui| {
                    if show_preview && pos == PreviewPos::Right {
                        if self.settings.show_shortcuts {
                            egui::TopBottomPanel::bottom("preview_right")
                                .resizable(true)
                                .default_height(self.settings.preview_height)
                                .height_range(80.0..=800.0)
                                .frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin::symmetric(0, 2)))
                                .show_inside(ui, |ui| self.preview_area(ui));
                        } else {
                            self.preview_area(ui);
                        }
                    }
                    if self.settings.show_shortcuts {
                        self.shortcuts_list(ui);
                    }
                });
            self.settings.preview_width = resp.response.rect.width();
        }
        let preview_left = show_preview && pos == PreviewPos::Left;
        if self.settings.show_tree || preview_left {
            let resp = egui::SidePanel::left("left")
                .resizable(true)
                .default_width(self.settings.tree_width)
                .width_range(120.0..=600.0)
                .frame(frame)
                .show(ctx, |ui| {
                    if preview_left {
                        if self.settings.show_tree {
                            egui::TopBottomPanel::bottom("preview")
                                .resizable(true)
                                .default_height(self.settings.preview_height)
                                .height_range(80.0..=800.0)
                                .frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin::symmetric(0, 2)))
                                .show_inside(ui, |ui| self.preview_area(ui));
                        } else {
                            self.preview_area(ui);
                        }
                    }
                    if self.settings.show_tree {
                        self.folder_tree(ui);
                    }
                });
            self.settings.tree_width = resp.response.rect.width();
        }
        if show_preview && pos == PreviewPos::Middle {
            let resp = egui::TopBottomPanel::bottom("preview_middle")
                .resizable(true)
                .default_height(self.settings.preview_height)
                .height_range(80.0..=800.0)
                .frame(frame)
                .show(ctx, |ui| self.preview_area(ui));
            self.settings.preview_height = resp.response.rect.height();
        }        egui::CentralPanel::default().frame(egui::Frame::new().fill(FACE).inner_margin(egui::Margin::same(2))).show(ctx, |ui| {
            let r = ui.available_rect_before_wrap();
            if ui.rect_contains_pointer(r) && ui.input(|i| i.pointer.any_pressed()) {
                self.tree_focus = false;
            }
            let bg = if self.settings.view == ViewMode::Thumbnails { THUMB_AREA } else { LIST_BG };
            ui.painter().rect_filled(r, 0.0, bg);
            bevel(ui.painter(), r, true);
            let inner = r.shrink(2.0);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(Align::Min)));
            child.set_clip_rect(inner);
            self.file_list(&mut child);
            ui.allocate_rect(r, Sense::hover());
        });
        self.update_preview_request(ctx);
    }

    fn path_box(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.path_text).text_color(LIST_INK).desired_width(ui.available_width() - 4.0));
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                let p = PathBuf::from(self.path_text.trim());
                if p.is_dir() {
                    self.open_folder(p);
                } else if p.is_file() {
                    if let Some(parent) = p.parent() {
                        self.open_folder(parent.to_path_buf());
                    }
                    self.open_viewer_at(&p);
                } else {
                    self.dialog = Dialog::Message(format!("Could not change into folder:\n{}", p.display()));
                    self.path_text = self.folder.to_string_lossy().to_string();
                }
            }
        });
    }

    fn browser_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let item = |ui: &mut egui::Ui, text: &str, key: &str| ui.add(egui::Button::new(text).shortcut_text(key)).clicked();
        let has_selection = !self.selected_paths().is_empty();
        classic_menu(ui, "File", |ui| {
            if item(ui, "New Folder", "") { self.new_folder(); ui.close_menu(); }
            if item(ui, "Open", "Enter") {
                if let Some(i) = self.focus { self.activate(i); }
                ui.close_menu();
            }
            ui.separator();
            if item(ui, "Print setup...", "") { self.print_setup(); ui.close_menu(); }
            let can_print = !self.printable_images().is_empty();
            if ui.add_enabled(can_print, egui::Button::new("Print...").shortcut_text("Ctrl+P")).on_disabled_hover_text("Select an image to print").clicked() {
                self.print_images();
                ui.close_menu();
            }
            ui.separator();
            if item(ui, "Exit", "Alt+X") { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
        });
        classic_menu(ui, "Edit", |ui| {
            let pick = |ui: &mut egui::Ui, text: &str, key: &str| ui.add_enabled(has_selection, egui::Button::new(text).shortcut_text(key)).clicked();
            if pick(ui, "Cut", "Ctrl+X") { self.clip_files(true); ui.close_menu(); }
            if pick(ui, "Copy", "Ctrl+C") { self.clip_files(false); ui.close_menu(); }
            if pick(ui, "Copy image", "Ctrl+Shift+C") {
                if let Some(p) = self.target_images().into_iter().next() { self.copy_image_of(ctx, &p); }
                ui.close_menu();
            }
            if item(ui, "Paste", "Ctrl+V") { self.paste_files(); ui.close_menu(); }
            if pick(ui, "Delete", "DEL") { self.open_delete(); ui.close_menu(); }
            ui.separator();
            if item(ui, "Select All Files", "Ctrl+A") { self.selected = (0..self.entries.len()).collect(); ui.close_menu(); }
            ui.separator();
            if pick(ui, "Copy to...", "Alt+C") { ui.close_menu(); self.copy_move_to(false); }
            if pick(ui, "Move to...", "Alt+M") { ui.close_menu(); self.copy_move_to(true); }
            if pick(ui, "Rename", "F2") { self.open_rename(); ui.close_menu(); }
            if pick(ui, "Describe...", "Ctrl+D") { self.open_describe(); ui.close_menu(); }
        });
        classic_menu(ui, "View", |ui| {
            classic_menu(ui, "Controls", |ui| {
                if check_item(ui, "Toolbar", "Ctrl+Shift+T", self.settings.show_toolbar) { self.settings.show_toolbar ^= true; }
                if check_item(ui, "Status Bar", "Ctrl+Shift+B", self.settings.show_status) { self.settings.show_status ^= true; }
                if check_item(ui, "Path Box", "Ctrl+Shift+D", self.settings.show_pathbox) { self.settings.show_pathbox ^= true; }
                if check_item(ui, "Folder Tree", "Ctrl+Shift+F", self.settings.show_tree) { self.settings.show_tree ^= true; }
                if check_item(ui, "Shortcuts", "Ctrl+Shift+Q", self.settings.show_shortcuts) { self.settings.show_shortcuts ^= true; }
                if check_item(ui, "Preview Area", "Ctrl+Shift+P", self.settings.show_preview) { self.settings.show_preview ^= true; }
            });
            classic_menu(ui, "Preview position", |ui| {
                for (pos, label, key) in [(PreviewPos::Left, "Left", "Ctrl+Shift+Left"), (PreviewPos::Middle, "Middle", "Ctrl+Shift+Down"), (PreviewPos::Right, "Right", "Ctrl+Shift+Right")] {
                    if check_item(ui, label, key, self.settings.preview_pos == pos) {
                        self.settings.preview_pos = pos;
                        self.settings.show_preview = true;
                        ui.close_menu();
                    }
                }
            });
            ui.separator();
            for (mode, label, key) in ViewMode::ALL {
                if check_item(ui, label, key, self.settings.view == mode) {
                    self.settings.view = mode;
                    ui.close_menu();
                }
            }
            ui.separator();
            classic_menu(ui, "Arrange Icons", |ui| {
                for (k, by) in SortBy::ALL.into_iter().enumerate() {
                    if check_item(ui, by.label(), format!("NumPad {k}"), self.settings.sort_by == by) {
                        self.settings.sort_by = by;
                        self.resort();
                        ui.close_menu();
                    }
                }
                ui.separator();
                if check_item(ui, "Forward", "NumPad +", !self.settings.sort_reverse) {
                    self.settings.sort_reverse = false;
                    self.resort();
                    ui.close_menu();
                }
                if check_item(ui, "Reverse", "NumPad -", self.settings.sort_reverse) {
                    self.settings.sort_reverse = true;
                    self.resort();
                    ui.close_menu();
                }
            });
            classic_menu(ui, "Show Columns", |ui| {
                for k in 1..6 {
                    let label = if k == 3 { "Date" } else { COLUMN_NAMES[k] };
                    if check_item(ui, label, format!("Ctrl+NUMPAD {}", k + 1), self.settings.columns_shown[k]) {
                        self.settings.columns_shown[k] ^= true;
                    }
                }
            });
            ui.separator();
            let before = (self.settings.show_hidden, self.settings.images_only);
            if check_item(ui, "Show hidden files", "Ctrl+H", self.settings.show_hidden) { self.settings.show_hidden ^= true; }
            if check_item(ui, "Hide non-images", "Ctrl+I", self.settings.images_only) { self.settings.images_only ^= true; }
            if before != (self.settings.show_hidden, self.settings.images_only) {
                self.reload_listing(self.focused_path());
            }
            ui.separator();
            if item(ui, "Refresh", "F5") { self.reload_listing(self.focused_path()); ui.close_menu(); }
            if item(ui, "Rebuild Thumbnails", "Shift+F5") { self.rebuild_thumbnails(); ui.close_menu(); }
        });
        classic_menu(ui, "Tools", |ui| {
            if item(ui, "Batch Convert...", "Ctrl+F") { self.open_convert(); ui.close_menu(); }
            ui.separator();
            if item(ui, "Options...", "Ctrl+O") { self.open_options(); ui.close_menu(); }
        });
        self.help_menu(ui);
    }

    pub(super) fn help_menu(&mut self, ui: &mut egui::Ui) {
        classic_menu(ui, "Help", |ui| {
            if ui.add(egui::Button::new("Contents").shortcut_text("F1")).clicked() { self.dialog = Dialog::Help; ui.close_menu(); }
            if ui.button("Keyboard").clicked() { self.dialog = Dialog::Keys; ui.close_menu(); }
            ui.add_enabled(false, egui::Button::new("Web page")).on_disabled_hover_text("This rebuild has no web page");
            ui.separator();
            if ui.button("About...").clicked() { self.dialog = Dialog::About; ui.close_menu(); }
        });
    }


    fn browser_toolbar(&mut self, ui: &mut egui::Ui) {
        bar_background(ui);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if tool_button(ui, "⬆", "Up One Level", "Change into the parent folder (Backspace)", false) { self.go_up(); }
            if tool_button(ui, "🖼", "View", "View the selected image or PDF (Enter)", false) {
                if let Some(i) = self.focus { self.activate(i); }
            }
            tool_separator(ui);
            for (mode, label, key) in ViewMode::ALL {
                if view_button(ui, mode, &format!("{label} ({key})"), self.settings.view == mode) {
                    self.settings.view = mode;
                    self.scroll_to_focus = true;
                }
            }
            tool_separator(ui);
            if tool_button(ui, "📋", "Copy to", "Copy the selected files to another folder (Alt+C)", false) { self.copy_move_to(false); }
            if tool_button(ui, "📂", "Move to", "Move the selected files to another folder (Alt+M)", false) { self.copy_move_to(true); }
            if tool_button(ui, "✖", "Delete", "Delete the selected files (DEL)", false) { self.open_delete(); }
            if tool_button(ui, "✏", "Rename", "Rename the selected file (F2)", false) { self.open_rename(); }
            if tool_button(ui, "📝", "Describe", "Edit the description for the selected file (Ctrl+D)", false) { self.open_describe(); }
            tool_separator(ui);
            if tool_button(ui, "🖶", "Print", "Print the selected images (Ctrl+P)", false) && !self.printable_images().is_empty() { self.print_images(); }
            tool_separator(ui);
            if tool_button(ui, "↻", "Refresh", "Refresh the contents of the folder tree, file list and shortcuts list (F5)", false) {
                self.shell_kids.clear();
                self.reload_listing(self.focused_path());
            }
            if tool_button(ui, "⚙", "Options", "Customize by changing software options (Ctrl+O)", false) { self.open_options(); }
            if tool_button(ui, "?", "Help", "Display on-line help table of contents (F1)", false) { self.dialog = Dialog::Help; }
        });
    }
    fn browser_status(&mut self, ui: &mut egui::Ui) {
        let (count, total) = self.entries.iter().filter(|e| !e.is_dir).fold((0, 0u64), |(c, t), e| (c + 1, t + e.size));
        let (sel_count, sel_size) = self.selected.iter().map(|&i| &self.entries[i]).filter(|e| !e.is_dir).fold((0, 0u64), |(c, t), e| (c + 1, t + e.size));
        let focus_text = self
            .focus
            .map(|i| {
                let e = &self.entries[i];
                if e.is_dir {
                    e.name.clone()
                } else {
                    format!("{}   {}   {}", e.name, if e.props.is_empty() { e.type_name() } else { e.props.clone() }, files::format_time(e.modified))
                }
            })
            .unwrap_or_default();
        let parts = [format!("Total {count} files ({})", files::human_total(total)), format!("{sel_count} selected ({})", files::human_total(sel_size)), focus_text];
        status_bar(ui, &parts, &[190.0, 150.0]);
    }

    fn update_preview_request(&mut self, ctx: &egui::Context) {
        if !self.settings.show_preview || !self.settings.auto_preview {
            return;
        }
        if let Some((p, t)) = &self.preview_wanted {
            let wait = Duration::from_millis(self.settings.preview_delay_ms as u64);
            if t.elapsed() >= wait {
                if !self.previews.contains_key(p) {
                    self.previews.insert(p.clone(), Slot::Pending);
                    self.loader.request_thumb(p.clone(), ThumbKind::Preview, 640, 480);
                }
                self.preview_wanted = None;
            } else {
                ctx.request_repaint_after(wait - t.elapsed());
            }
        }
    }

    fn preview_area(&mut self, ui: &mut egui::Ui) {
        let r = ui.available_rect_before_wrap();
        ui.allocate_rect(r, Sense::hover());
        let painter = ui.painter_at(r);
        painter.rect_filled(r, 0.0, Color32::from_gray(241));
        bevel(&painter, r, true);
        let inner = r.shrink(4.0);
        let Some(path) = self.focused_path().filter(|p| decode::is_image(p)) else {
            painter.text(inner.center(), Align2::CENTER_CENTER, "Preview", FontId::proportional(12.0), MUTED);
            return;
        };
        match self.previews.get(&path) {
            Some(Slot::Ready(tex)) => {
                let s = tex.size_vec2();
                let k = match self.settings.preview_size {
                    1 => 1.0,
                    2 => 0.5,
                    3 => 0.25,
                    4 => 0.125,
                    _ => (inner.width() / s.x).min(inner.height() / s.y).min(1.0),
                };
                let rect = Rect::from_center_size(inner.center(), s * k);
                painter.image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
            Some(Slot::Failed) => {
                painter.text(inner.center(), Align2::CENTER_CENTER, "The image could not be read.", FontId::proportional(12.0), MUTED);
            }
            _ => {
                painter.text(inner.center(), Align2::CENTER_CENTER, "Loading...", FontId::proportional(12.0), MUTED);
                if self.preview_wanted.is_none() && !self.previews.contains_key(&path) {
                    self.preview_wanted = Some((path, Instant::now()));
                }
            }
        }
    }

    fn file_list(&mut self, ui: &mut egui::Ui) {
        if self.entries.is_empty() {
            ui.add_space(8.0);
            ui.label(egui::RichText::new("  (This folder is empty)").color(MUTED));
            return;
        }
        let mut c = Clicks { clicked: None, double: None, mods: ui.input(|i| i.modifiers) };
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        if let Some(r) = self.renaming.as_mut() {
            r.drawn = false;
        }
        if self.settings.view != ViewMode::Details {
            self.columns_fitted = 0;
        }
        self.tip_item = None;
        match self.settings.view {
            ViewMode::Details => self.details_view(ui, &mut c),
            ViewMode::List => self.list_view(ui, &mut c),
            _ => self.grid_view(ui, &mut c),
        }
        self.file_tooltip(ui);
        if let Some(i) = self.drag_out.take() {
            self.drag_files_out(i);
        }
        if let Some(apply) = self.renaming.as_ref().and_then(|r| r.finish) {
            if let Some(r) = self.renaming.take() {
                if apply {
                    self.rename(&r.path, r.text.trim());
                }
            }
        }
        if self.renaming.as_ref().is_some_and(|r| r.started && !r.drawn) && !self.scroll_to_focus {
            if let Some(r) = self.renaming.take() {
                if self.index_of.contains_key(&r.path) {
                    self.rename(&r.path, r.text.trim());
                }
            }
        }
        self.scroll_to_focus = false;
        if let Some((i, ctrl, shift)) = c.clicked {
            self.set_focus(i, ctrl, shift);
            self.scroll_to_focus = false;
        }
        if let Some(i) = c.double {
            self.activate(i);
        }
    }

    fn row_colors(&self, i: usize) -> (Option<Color32>, Color32) {
        let e = &self.entries[i];
        if self.selected.contains(&i) {
            (Some(highlight()), highlight_text())
        } else if let Some(c) = e.format.and_then(|f| row_tint(f, self.settings.hilite_mode)) {
            (Some(c), LIST_INK)
        } else {
            (None, LIST_INK)
        }
    }

    fn drag_files_out(&mut self, i: usize) {
        let Some(hwnd) = self.hwnd else { return };
        if !self.selected.contains(&i) {
            self.set_focus(i, false, false);
        }
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        self.tip_shown = false;
        crate::shell::drag_files(hwnd, &paths);
        self.release_after_drag = true;
        self.quick_refresh();
    }

    fn file_tooltip(&mut self, ui: &egui::Ui) {
        const DELAY: f64 = 0.5;
        let (now, still, pressed, scrolled) = ui.input(|i| (i.time, i.pointer.is_still(), i.pointer.any_pressed(), i.smooth_scroll_delta != Vec2::ZERO));
        let Some(i) = self.tip_item.filter(|_| self.settings.infotips) else {
            self.tip_shown = false;
            self.tip_since = None;
            self.tip_for = None;
            return;
        };
        if self.tip_for != Some(i) {
            self.tip_for = Some(i);
            self.tip_shown = false;
            self.tip_since = Some(now);
        }
        if pressed || scrolled {
            self.tip_shown = false;
            self.tip_since = Some(now);
            return;
        }
        if !self.tip_shown {
            let since = *self.tip_since.get_or_insert(now);
            if !still {
                self.tip_since = Some(now);
                ui.ctx().request_repaint_after_secs(DELAY as f32);
                return;
            }
            if now - since < DELAY {
                ui.ctx().request_repaint_after_secs((DELAY - (now - since)) as f32);
                return;
            }
            self.tip_shown = true;
        }
        let this = &*self;
        egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), egui::Id::new("file-tip"), |ui| this.file_tip(ui, i));
    }

    fn file_tip(&self, ui: &mut egui::Ui, i: usize) {
        let e = &self.entries[i];
        ui.spacing_mut().item_spacing.y = 1.0;
        let name = if e.is_dir { e.name.clone() } else { Path::new(&e.name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| e.name.clone()) };
        ui.label(egui::RichText::new(name).font(bold_font(13.0)).color(INK));
        let body = |ui: &mut egui::Ui, text: String| ui.label(egui::RichText::new(text).font(FontId::proportional(13.0)).color(INK));
        body(ui, files::format_local_time(e.modified).replace('/', "-"));
        if e.is_dir {
            return;
        }
        let taken = if e.format.is_some() {
            self.taken.borrow_mut().entry(e.path.clone()).or_insert_with(|| decode::exif_date_taken(&e.path)).clone()
        } else {
            None
        };
        body(ui, taken.unwrap_or_else(|| " ".into()));
        body(ui, format!("{} KiB", (e.size + 1023) / 1024));
    }

    fn handle_item(&mut self, resp: &egui::Response, i: usize, c: &mut Clicks) {
        if resp.clicked() || resp.secondary_clicked() {
            self.tree_focus = false;
        }
        if resp.clicked() {
            c.clicked = Some((i, c.mods.command, c.mods.shift));
        }
        if resp.double_clicked() {
            c.double = Some(i);
        }
        if resp.secondary_clicked() && !self.selected.contains(&i) {
            c.clicked = Some((i, false, false));
        }
        if self.scroll_to_focus && self.focus == Some(i) {
            resp.scroll_to_me(None);
        }
        if resp.drag_started_by(egui::PointerButton::Primary) && !self.renaming_item(i) {
            self.drag_out = Some(i);
        }
        if resp.hovered() && !self.renaming_item(i) {
            self.tip_item = Some(i);
        }
        resp.context_menu(|ui| {
            let e = self.entries[i].clone();
            if ui.button(if e.is_dir { "Open" } else if e.format.is_some() || decode::is_paged_document(&e.path) { "View" } else { "Open" }).clicked() {
                self.activate(i);
                ui.close_menu();
            }
            if cfg!(windows) && e.format.is_some() {
                if ui.button("Edit").clicked() {
                    ui.close_menu();
                    self.open_in_editor(&e.path);
                }
            } else if !e.is_dir && ui.button("Open with default program").clicked() {
                open_with_shell(&e.path);
                ui.close_menu();
            }
            ui.separator();
            if e.format.is_some() && ui.button("Batch Convert...").clicked() {
                self.open_convert();
                ui.close_menu();
            }
            if ui.button("Rename").clicked() {
                self.open_rename();
                ui.close_menu();
            }
            if ui.button("Delete").clicked() {
                self.open_delete();
                ui.close_menu();
            }
        });
    }

    fn name_width(&self, ui: &egui::Ui) -> f32 {
        self.entries.iter().map(|e| ui.fonts(|f| f.layout_no_wrap(e.name.clone(), FontId::proportional(NAME_FONT), INK).size().x)).fold(60.0f32, f32::max).min(320.0)
    }

    fn small_item(&self, ui: &egui::Ui, rect: Rect, i: usize) {
        let e = &self.entries[i];
        file_icon(ui.painter(), Rect::from_min_size(Pos2::new(rect.left() + 3.0, rect.top() + 1.0), Vec2::new(15.0, 15.0)), e.is_dir, e.format, &e.name, self.settings.system_icons);
        let (bg, fg) = self.row_colors(i);
        let galley = ui.painter().layout_no_wrap(e.name.clone(), FontId::proportional(NAME_FONT), fg);
        let tr = Rect::from_min_size(Pos2::new(rect.left() + 21.0, rect.top()), Vec2::new((galley.size().x + 4.0).min(rect.width() - 24.0), ROW_H));
        if let Some(bg) = bg {
            ui.painter().rect_filled(tr, 0.0, bg);
        }
        ui.painter_at(tr).galley(Pos2::new(tr.left() + 2.0, rect.center().y - galley.size().y / 2.0), galley, fg);
        if self.focus == Some(i) {
            focus_rect(ui.painter(), tr);
        }
    }

    fn request_props(&mut self, i: usize) {
        let e = &self.entries[i];
        if e.format.is_some() && e.props.is_empty() && !self.thumbs.contains_key(&e.path) {
            self.thumbs.insert(e.path.clone(), Slot::Pending);
            self.loader.request_thumb(e.path.clone(), ThumbKind::Thumb, self.settings.thumb_w * 2, self.settings.thumb_h * 2);
        }
    }

    fn fitted_width(&self, ui: &egui::Ui, k: usize) -> f32 {
        let font = FontId::proportional(NAME_FONT);
        let header_w = ui.fonts(|f| f.layout_no_wrap(COLUMN_NAMES[k].to_string(), FontId::proportional(12.0), INK).size().x) + 14.0;
        let widest = self.entries.iter().map(|e| ui.fonts(|f| f.layout_no_wrap(cell_text(e, k), font.clone(), INK).size().x)).fold(0.0f32, f32::max);
        let icon = if k == 0 { 24.0 } else { 0.0 };
        (widest + icon + 14.0).max(header_w)
    }

    fn auto_fit_columns(&mut self, ui: &egui::Ui, shown: &[usize]) {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        shown.hash(&mut h);
        ui.ctx().pixels_per_point().to_bits().hash(&mut h);
        for e in &self.entries {
            for &k in shown {
                cell_text(e, k).hash(&mut h);
            }
        }
        let print = h.finish();
        if print != self.columns_fitted {
            self.columns_fitted = print;
            for &k in shown {
                self.settings.column_widths[k] = self.fitted_width(ui, k);
            }
        }
    }

    fn details_view(&mut self, ui: &mut egui::Ui, c: &mut Clicks) {
        let shown: Vec<usize> = (0..6).filter(|&k| k == 0 || self.settings.columns_shown[k]).collect();
        if self.settings.column_autowidth {
            self.auto_fit_columns(ui, &shown);
        }
        let total_w: f32 = shown.iter().map(|&k| self.settings.column_widths[k]).sum();
        let header = Rect::from_min_size(ui.max_rect().min, Vec2::new(ui.max_rect().width(), ROW_H + 2.0));
        let mut x = header.left();
        for &k in &shown {
            let w = self.settings.column_widths[k];
            let rect = Rect::from_min_size(Pos2::new(x, header.top()), Vec2::new(w, header.height()));
            let resp = ui.interact(rect, ui.id().with(("col", k)), Sense::click());
            ui.painter().rect_filled(rect, 0.0, if resp.hovered() { HOVER } else { Color32::WHITE });
            ui.painter().line_segment([rect.right_top() - Vec2::new(0.5, 0.0), rect.right_bottom() - Vec2::new(0.5, 0.0)], Stroke::new(1.0_f32, Color32::from_gray(229)));
            ui.painter().line_segment([rect.left_bottom() - Vec2::new(0.0, 0.5), rect.right_bottom() - Vec2::new(0.0, 0.5)], Stroke::new(1.0_f32, Color32::from_gray(229)));
            ui.painter_at(rect).text(Pos2::new(rect.left() + 6.0, rect.center().y), Align2::LEFT_CENTER, COLUMN_NAMES[k], FontId::proportional(12.0), INK);
            if resp.clicked() {
                let by = [SortBy::Name, SortBy::Size, SortBy::Type, SortBy::Date, SortBy::ImageProperties, SortBy::Description][k];
                if self.settings.sort_by == by {
                    self.settings.sort_reverse ^= true;
                } else {
                    self.settings.sort_by = by;
                    self.settings.sort_reverse = false;
                }
                self.resort();
            }
            let grip = Rect::from_center_size(Pos2::new(x + w, header.center().y), Vec2::new(8.0, header.height()));
            let edge = ui.interact(grip, ui.id().with(("col-edge", k)), Sense::click_and_drag());
            if edge.hovered() || edge.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
            }
            if edge.dragged() {
                self.settings.column_widths[k] = (self.settings.column_widths[k] + edge.drag_delta().x).clamp(24.0, 2000.0);
            }
            if edge.double_clicked() {
                self.settings.column_widths[k] = self.fitted_width(ui, k);
            }
            x += w;
        }
        let rest = Rect::from_min_max(Pos2::new(x, header.top()), header.right_bottom());
        if rest.width() > 0.0 {
            ui.painter().rect_filled(rest, 0.0, Color32::WHITE);
            ui.painter().line_segment([rest.left_bottom() - Vec2::new(0.0, 0.5), rest.right_bottom() - Vec2::new(0.0, 0.5)], Stroke::new(1.0_f32, Color32::from_gray(229)));
        }
        ui.add_space(header.height());
        let n = self.entries.len();
        egui::ScrollArea::both().auto_shrink([false, false]).id_salt("details").show_rows(ui, ROW_H, n, |ui, range| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if self.scroll_to_focus {
                if let Some(f) = self.focus {
                    if !range.contains(&f) {
                        let top = ui.min_rect().top() + (f as f32 - range.start as f32) * ROW_H;
                        ui.scroll_to_rect(Rect::from_min_size(Pos2::new(ui.min_rect().left(), top), Vec2::new(1.0, ROW_H)), None);
                    }
                }
            }
            for i in range {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w.max(ui.available_width()), ROW_H), Sense::click_and_drag());
                self.request_props(i);
                let (bg, fg) = self.row_colors(i);
                let e = &self.entries[i];
                let label_only = self.selected.contains(&i) && !self.settings.full_row_select;
                let (row_bg, fg_rest) = if label_only { (e.format.and_then(|f| row_tint(f, self.settings.hilite_mode)), LIST_INK) } else { (bg, fg) };
                if let Some(bg) = row_bg {
                    ui.painter().rect_filled(Rect::from_min_size(rect.min, Vec2::new(total_w, ROW_H)), 0.0, bg);
                }
                if label_only {
                    let name_w = ui.painter().layout_no_wrap(e.name.clone(), FontId::proportional(NAME_FONT), fg).size().x;
                    let label = Rect::from_min_size(Pos2::new(rect.left() + 21.0, rect.top()), Vec2::new((name_w + 6.0).min(self.settings.column_widths[0] - 23.0), ROW_H));
                    ui.painter().rect_filled(label, 0.0, highlight());
                }
                let grid = Stroke::new(1.0_f32, if self.settings.gridlines { Color32::from_gray(235) } else { Color32::TRANSPARENT });
                let mut x = rect.left();
                for &k in &shown {
                    let w = self.settings.column_widths[k];
                    let cell = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(w, ROW_H));
                    let painter = ui.painter_at(cell.shrink2(Vec2::new(2.0, 0.0)));
                    let font = FontId::proportional(NAME_FONT);
                    let fg = if k == 0 { fg } else { fg_rest };
                    match k {
                        0 => {
                            file_icon(&painter, Rect::from_min_size(Pos2::new(cell.left() + 3.0, cell.top() + 1.0), Vec2::new(15.0, 15.0)), e.is_dir, e.format, &e.name, self.settings.system_icons);
                            painter.text(Pos2::new(cell.left() + 22.0, cell.center().y), Align2::LEFT_CENTER, &e.name, font, fg);
                        }
                        1 => {
                            if !e.is_dir {
                                painter.text(Pos2::new(cell.right() - 6.0, cell.center().y), Align2::RIGHT_CENTER, files::human_size(e.size), font, fg);
                            }
                        }
                        2 => { painter.text(Pos2::new(cell.left() + 4.0, cell.center().y), Align2::LEFT_CENTER, e.type_name(), font, fg); }
                        3 => { painter.text(Pos2::new(cell.left() + 4.0, cell.center().y), Align2::LEFT_CENTER, files::format_time(e.modified), font, fg); }
                        4 => { painter.text(Pos2::new(cell.left() + 4.0, cell.center().y), Align2::LEFT_CENTER, &e.props, font, fg); }
                        5 => { painter.text(Pos2::new(cell.left() + 4.0, cell.center().y), Align2::LEFT_CENTER, &e.description, font, fg); }
                        _ => {}
                    }
                    ui.painter().line_segment([cell.right_top(), cell.right_bottom()], grid);
                    x += w;
                }
                ui.painter().line_segment([Pos2::new(rect.left(), rect.bottom() - 0.5), Pos2::new(rect.left() + total_w, rect.bottom() - 0.5)], grid);
                if self.renaming_item(i) {
                    let w = self.settings.column_widths[0];
                    self.rename_editor(ui, Rect::from_min_max(Pos2::new(rect.left() + 20.0, rect.top()), Pos2::new(rect.left() + w - 2.0, rect.bottom())), FontId::proportional(NAME_FONT), false);
                }
                self.handle_item(&resp, i, c);
            }
        });
    }

    fn list_view(&mut self, ui: &mut egui::Ui, c: &mut Clicks) {
        let rows = ((ui.available_height() - 16.0) / ROW_H).floor().max(1.0) as usize;
        self.list_rows = rows;
        let col_w = self.name_width(ui) + 32.0;
        let n = self.entries.len();
        egui::ScrollArea::horizontal().auto_shrink([false, false]).id_salt("list").show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let mut start = 0;
                while start < n {
                    let end = (start + rows).min(n);
                    ui.vertical(|ui| {
                        for i in start..end {
                            let (rect, resp) = ui.allocate_exact_size(Vec2::new(col_w, ROW_H), Sense::click_and_drag());
                            if ui.is_rect_visible(rect) {
                                self.small_item(ui, rect, i);
                            }
                            if self.renaming_item(i) {
                                self.rename_editor(ui, Rect::from_min_max(Pos2::new(rect.left() + 19.0, rect.top()), Pos2::new(rect.right() - 2.0, rect.bottom())), FontId::proportional(NAME_FONT), false);
                            }
                            self.handle_item(&resp, i, c);
                        }
                    });
                    start = end;
                }
            });
        });
    }

    fn grid_view(&mut self, ui: &mut egui::Ui, c: &mut Clicks) {
        let small = self.settings.view == ViewMode::SmallIcons;
        let thumbs = self.settings.view == ViewMode::Thumbnails;
        let b = self.settings.thumb_border as f32;
        let (img_w, img_h) = if thumbs { (self.settings.thumb_w as f32, self.settings.thumb_h as f32) } else { (32.0, 32.0) };
        let label_h = 28.0;
        let pad = self.settings.thumb_margin as f32;
        let gap = self.settings.cell_spacing as f32;
        let (cell_w, cell_h) = if small {
            (self.name_width(ui) + 32.0, ROW_H + 1.0)
        } else if thumbs {
            (img_w + 2.0 * (b + pad) + gap, img_h + 2.0 * (b + pad) + xn_labels_height(&self.settings) + gap)
        } else {
            (76.0, 32.0 + label_h + 10.0)
        };
        let avail_w = ui.available_width() - 14.0;
        let cols = ((avail_w / cell_w).floor() as usize).max(1);
        self.grid_columns = cols;
        let n = self.entries.len();
        let rows = (n + cols - 1) / cols;
        let pixels = ui.ctx().pixels_per_point();
        let mut requests = Vec::new();
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("grid").show_rows(ui, cell_h, rows, |ui, range| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if self.scroll_to_focus {
                if let Some(f) = self.focus {
                    let row = f / cols;
                    if !range.contains(&row) {
                        let top = ui.min_rect().top() + (row as f32 - range.start as f32) * cell_h;
                        ui.scroll_to_rect(Rect::from_min_size(Pos2::new(ui.min_rect().left(), top), Vec2::new(1.0, cell_h)), None);
                    }
                }
            }
            for row in range {
                ui.horizontal(|ui| {
                    for col in 0..cols {
                        let i = row * cols + col;
                        if i >= n {
                            break;
                        }
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(cell_w, cell_h), Sense::click_and_drag());
                        if small {
                            self.small_item(ui, rect, i);
                        } else {
                            let e = &self.entries[i];
                            let (bg, fg) = self.row_colors(i);
                            let frame = Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 4.0 + (img_h + 2.0 * b) / 2.0), Vec2::new(img_w + 2.0 * b, img_h + 2.0 * b));
                            if thumbs {
                                let pic = self.thumbs.get(&e.path);
                                if pic.is_none() && (e.format.is_some() || !e.is_dir && decode::is_paged_document(&e.path)) {
                                    requests.push(e.path.clone());
                                }
                                xn_thumb_cell(ui.painter(), rect.shrink(gap / 2.0), e, pic, self.selected.contains(&i), resp.hovered(), self.focus == Some(i), &self.settings, pixels);
                            } else {
                                file_icon(ui.painter(), Rect::from_center_size(frame.center(), Vec2::splat(32.0)), e.is_dir, e.format, &e.name, self.settings.system_icons);
                                let label_rect = Rect::from_min_size(Pos2::new(rect.left() + 2.0, frame.bottom() + 3.0), Vec2::new(cell_w - 4.0, label_h));
                                let galley = ui.painter().layout(e.name.clone(), FontId::proportional(11.5), fg, label_rect.width());
                                let gw = galley.size().x.min(label_rect.width());
                                let tr = Rect::from_min_size(Pos2::new(label_rect.center().x - gw / 2.0 - 2.0, label_rect.top()), Vec2::new(gw + 4.0, galley.size().y.min(label_h)));
                                if let Some(bg) = bg {
                                    ui.painter().rect_filled(tr, 0.0, bg);
                                }
                                ui.painter_at(label_rect).galley(Pos2::new(tr.left() + 2.0, tr.top()), galley, fg);
                            }
                        }
                        if self.renaming_item(i) {
                            let (r, font, centred) = if small {
                                (Rect::from_min_max(Pos2::new(rect.left() + 19.0, rect.top()), Pos2::new(rect.right() - 2.0, rect.bottom())), FontId::proportional(NAME_FONT), false)
                            } else if thumbs {
                                let cell = rect.shrink(gap / 2.0);
                                let line = xn_label_line(&self.settings);
                                let y = cell.bottom() - xn_labels_height(&self.settings) + 3.0 + line * 0.5;
                                (Rect::from_center_size(Pos2::new(cell.center().x, y), Vec2::new(cell.width() - 6.0, line + 3.0)), label_font(&self.settings.label_font, 12.0), self.settings.label_align == 1)
                            } else {
                                let top = rect.top() + 4.0 + img_h + 2.0 * b + 3.0;
                                (Rect::from_min_size(Pos2::new(rect.left() + 2.0, top), Vec2::new(cell_w - 4.0, 17.0)), FontId::proportional(11.5), true)
                            };
                            self.rename_editor(ui, r, font, centred);
                        }
                        self.handle_item(&resp, i, c);
                    }
                });
            }
        });
        let (tw, th) = ((self.settings.thumb_w as f32 * pixels) as u32, (self.settings.thumb_h as f32 * pixels) as u32);
        for p in requests {
            self.thumbs.insert(p.clone(), Slot::Pending);
            self.loader.request_thumb(p, ThumbKind::Thumb, tw.max(16), th.max(16));
        }
    }

    pub(super) fn open_rename(&mut self) {
        let target = if self.mode == Mode::Viewer { self.images.get(self.current).cloned() } else { self.focused_path() };
        if let Some(path) = target {
            self.start_rename(path);
        }
    }

    pub(super) fn start_rename(&mut self, path: PathBuf) {
        match self.index_of.get(&path).copied() {
            Some(i) if self.mode == Mode::Browser => {
                self.set_focus(i, false, false);
                self.scroll_to_focus = true;
                self.tree_focus = false;
                self.renaming = Some(InlineRename { text: files::display_name(&path), path, started: false, drawn: false, finish: None });
            }
            _ => self.dialog = Dialog::Rename { text: files::display_name(&path), path },
        }
    }

    fn renaming_item(&self, i: usize) -> bool {
        self.renaming.as_ref().is_some_and(|r| self.index_of.get(&r.path) == Some(&i))
    }

    fn rename_editor(&mut self, ui: &mut egui::Ui, rect: Rect, font: FontId, centred: bool) {
        let Some(r) = self.renaming.as_mut() else { return };
        r.drawn = true;
        let id = egui::Id::new(("inline-rename", &r.path));
        ui.painter().rect_filled(rect, 0.0, Color32::WHITE);
        ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0_f32, Color32::from_gray(90)), egui::StrokeKind::Inside);
        let mut edit = egui::TextEdit::singleline(&mut r.text).id(id).font(font).text_color(LIST_INK).frame(false).margin(egui::Margin::symmetric(3, 0)).desired_width(rect.width() - 6.0);
        if centred {
            edit = edit.horizontal_align(Align::Center);
        }
        let resp = ui.put(rect, edit);
        if !r.started {
            r.started = true;
            resp.request_focus();
            let is_dir = r.path.is_dir();
            let chars = r.text.chars().count();
            let stem = if is_dir { chars } else { r.text.rfind('.').filter(|&p| p > 0).map(|p| r.text[..p].chars().count()).unwrap_or(chars) };
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(stem))));
            state.store(ui.ctx(), id);
            return;
        }
        if resp.lost_focus() {
            r.finish = Some(!ui.input(|i| i.key_pressed(Key::Escape)));
        }
    }

    pub(super) fn open_delete(&mut self) {
        let paths: Vec<PathBuf> = if self.mode == Mode::Viewer { self.images.get(self.current).cloned().into_iter().collect() } else { self.selected_paths() };
        if paths.is_empty() {
            return;
        }
        if self.settings.confirm_delete {
            self.dialog = Dialog::Delete { paths };
        } else {
            self.do_delete(paths);
        }
    }

    pub(super) fn do_delete(&mut self, paths: Vec<PathBuf>) {
        if let Err(e) = files::delete(&paths, !self.settings.no_recycle) {
            self.dialog = Dialog::Message(e);
        }
        if self.mode == Mode::Viewer {
            self.images.retain(|p| !paths.contains(p));
            self.cache.retain(|p, _| !paths.contains(p));
            if self.images.is_empty() || self.settings.exit_after_delete {
                self.back_to_browser();
            } else {
                self.current = self.current.min(self.images.len() - 1);
                self.show_current();
            }
        }
        let next = self.focus.and_then(|i| self.entries.get(i + 1)).map(|e| e.path.clone());
        self.reload_listing(next);
    }

    pub(super) fn open_convert(&mut self) {
        let paths: Vec<PathBuf> = if self.mode == Mode::Viewer { self.images.get(self.current).cloned().into_iter().collect() } else { self.selected_images() };
        if paths.is_empty() {
            self.dialog = Dialog::Message("You must make a selection".into());
        } else {
            self.open_batch(paths);
        }
    }
}

fn view_button(ui: &mut egui::Ui, mode: ViewMode, tip: &str, on: bool) -> bool {
    let tooltips = ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::new("tooltips")).unwrap_or(true));
    let (resp, area) = flat_button(ui, Vec2::new(TOOL_SIZE, TOOL_SIZE), tip, on, tooltips);
    let name = match mode {
        ViewMode::Thumbnails => "view_thumbnails",
        ViewMode::LargeIcons => "view_large",
        ViewMode::SmallIcons => "view_small",
        ViewMode::List => "view_list",
        ViewMode::Details => "view_details",
    };
    if let Some(tex) = super::skin::icon(name) {
        draw_icon(ui.painter(), ui.ctx(), tex, area.center());
        return resp.clicked();
    }
    let ink = INK;
    let r = Rect::from_center_size(area.center(), Vec2::new(14.0, 12.0));
    let p = ui.painter();
    let line = Stroke::new(1.0_f32, ink);
    match mode {
        ViewMode::Thumbnails => {
            for (x, y) in [(0.0, 0.0), (8.0, 0.0), (0.0, 7.0), (8.0, 7.0)] {
                p.rect_filled(Rect::from_min_size(r.min + Vec2::new(x, y), Vec2::new(6.0, 5.0)), 0.0, ink);
            }
        }
        ViewMode::LargeIcons => {
            for (x, y) in [(0.0, 0.0), (8.0, 0.0), (0.0, 7.0), (8.0, 7.0)] {
                p.rect_stroke(Rect::from_min_size(r.min + Vec2::new(x, y), Vec2::new(6.0, 5.0)), 0.0, line, egui::StrokeKind::Inside);
            }
        }
        ViewMode::SmallIcons => {
            for row in 0..3 {
                for col in 0..2 {
                    let o = r.min + Vec2::new(col as f32 * 8.0, row as f32 * 4.5);
                    p.rect_filled(Rect::from_min_size(o, Vec2::new(2.5, 2.5)), 0.0, ink);
                    p.line_segment([o + Vec2::new(3.5, 1.2), o + Vec2::new(6.5, 1.2)], line);
                }
            }
        }
        ViewMode::List => {
            for row in 0..4 {
                let o = r.min + Vec2::new(0.0, row as f32 * 3.3);
                p.rect_filled(Rect::from_min_size(o, Vec2::new(2.0, 2.0)), 0.0, ink);
                p.line_segment([o + Vec2::new(3.5, 1.0), o + Vec2::new(14.0, 1.0)], line);
            }
        }
        ViewMode::Details => {
            p.rect_stroke(r, 0.0, line, egui::StrokeKind::Inside);
            for row in 1..4 {
                let y = r.top() + row as f32 * 3.0;
                p.line_segment([Pos2::new(r.left(), y), Pos2::new(r.right(), y)], line);
            }
            p.line_segment([Pos2::new(r.left() + 6.0, r.top()), Pos2::new(r.left() + 6.0, r.bottom())], line);
        }
    }
    resp.clicked()
}

fn cell_text(e: &files::Entry, column: usize) -> String {
    match column {
        0 => e.name.clone(),
        1 if !e.is_dir => files::human_size(e.size),
        2 => e.type_name(),
        3 => files::format_time(e.modified),
        4 => e.props.clone(),
        5 => e.description.clone(),
        _ => String::new(),
    }
}

fn xn_label_line(set: &Settings) -> f32 {
    if set.label_spacing { 18.0 } else { 15.5 }
}

fn xn_labels_height(set: &Settings) -> f32 {
    xn_label_line(set) * 3.0 + 6.0
}

fn xn_thumb_cell(p: &egui::Painter, cell: Rect, e: &files::Entry, pic: Option<&Slot>, selected: bool, hovered: bool, focused: bool, set: &Settings, pixels: f32) {
    let rgb = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
    let border = set.thumb_border as f32;
    let pad = set.thumb_margin as f32;
    if set.cell_bg_on {
        let bg = rgb(set.cell_bg);
        p.rect_filled(cell, 0.0, if hovered && !selected { bg.lerp_to_gamma(Color32::WHITE, 0.35) } else { bg });
    } else if hovered && !selected {
        p.rect_filled(cell, 0.0, HOVER);
    }
    if set.cell_border_on {
        p.rect_stroke(cell, 0.0, Stroke::new(1.0_f32, rgb(set.cell_border)), egui::StrokeKind::Inside);
    }
    let labels = Rect::from_min_max(Pos2::new(cell.left() + 1.0, cell.bottom() - xn_labels_height(set)), Pos2::new(cell.right() - 1.0, cell.bottom() - 1.0));
    let area = Rect::from_min_max(cell.min + Vec2::splat(pad + border), Pos2::new(cell.right() - pad - border, labels.top() - pad - border));
    let edge = if selected { highlight() } else { rgb(set.thumb_border_color) };
    match pic {
        Some(Slot::Ready(tex)) => {
            let s = tex.size_vec2() / pixels;
            let k = (area.width() / s.x).min(area.height() / s.y).min(1.0);
            let size = s * k;
            let y = match set.image_align {
                0 => area.top() + size.y / 2.0,
                2 => area.bottom() - size.y / 2.0,
                _ => area.center().y,
            };
            let r = Rect::from_center_size(Pos2::new(area.center().x, y), size);
            let framed = r.expand(border);
            if set.thumb_shadow {
                for (k, a) in [(4.0, 18u8), (3.0, 26), (2.0, 34), (1.0, 40)] {
                    p.rect_filled(framed.translate(Vec2::splat(k)).expand(k * 0.25), 2.0, Color32::from_black_alpha(a));
                }
            }
            p.rect_filled(framed, 0.0, edge);
            p.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        _ => {
            let side = area.height().min(area.width()).min(64.0);
            file_icon(p, Rect::from_center_size(area.center(), Vec2::splat(side)), e.is_dir, e.format, &e.name, set.system_icons);
        }
    }
    if focused {
        focus_rect(p, cell.shrink(1.0));
    }
    let ink = if selected {
        p.rect_filled(labels, 0.0, highlight());
        highlight_text()
    } else {
        INK
    };
    let line = xn_label_line(set);
    let font = label_font(&set.label_font, 12.0);
    let clip = p.with_clip_rect(labels.shrink2(Vec2::new(4.0, 0.0)));
    let second = if e.is_dir {
        String::new()
    } else {
        let dims = e.props.split('x').take(2).collect::<Vec<_>>();
        let kb = (e.size + 1023) / 1024;
        if dims.len() == 2 { format!("{}x{} - {}", dims[0], dims[1], kb) } else { kb.to_string() }
    };
    for (k, text) in [e.name.clone(), second, files::format_local_time(e.modified)].into_iter().enumerate() {
        if text.is_empty() {
            continue;
        }
        let text = ellipsize(p, &text, &font, labels.width() - 8.0);
        let y = labels.top() + 3.0 + line * (k as f32 + 0.5);
        let (x, align) = match set.label_align {
            0 => (labels.left() + 4.0, Align2::LEFT_CENTER),
            2 => (labels.right() - 4.0, Align2::RIGHT_CENTER),
            _ => (labels.center().x, Align2::CENTER_CENTER),
        };
        clip.text(Pos2::new(x, y), align, text, font.clone(), ink);
    }
}

fn ellipsize(p: &egui::Painter, text: &str, font: &FontId, width: f32) -> String {
    let fits = |t: &str| p.layout_no_wrap(t.to_string(), font.clone(), INK).size().x <= width;
    if fits(text) {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 0 {
        n -= 1;
        let t: String = chars[..n].iter().collect::<String>() + "...";
        if fits(&t) {
            return t;
        }
    }
    "...".into()
}
