
use super::*;
use egui::{Align2, FontId, Sense};

const PAGES: [(&str, u32); 6] = [
    ("Browser", 238),
    ("File List", 237),
    ("Thumbnails", 239),
    ("Viewer", 234),
    ("Filing", 20001),
    ("Miscellaneous", 235),
];

const DX: f32 = 1.5;
const DY: f32 = 1.625;
const OPT_FONT: f32 = 11.5;
const PAGE_W: f32 = 300.0 * DX;
const PAGE_H: f32 = 170.0 * DY;

pub(super) struct OptionsState {
    pub draft: Box<Settings>,
    pub tab: usize,
    pub from_viewer: bool,
}

struct Page<'a> {
    ui: &'a mut egui::Ui,
    origin: Pos2,
}

fn plain(text: &str) -> String {
    text.replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&")
}

impl Page<'_> {
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.origin + Vec2::new(x * DX, y * DY), Vec2::new(w * DX, h * DY))
    }

    fn text(&mut self, x: f32, y: f32, text: &str) {
        let p = self.origin + Vec2::new(x * DX, y * DY);
        self.ui.painter().text(p, Align2::LEFT_TOP, plain(text), FontId::proportional(OPT_FONT), INK);
    }

    fn pt(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.origin + Vec2::new(x, y), Vec2::new(w, h))
    }

    fn label_pt(&mut self, x: f32, y: f32, text: &str) {
        let p = self.origin + Vec2::new(x, y);
        self.ui.painter().text(p, Align2::LEFT_CENTER, text, FontId::proportional(OPT_FONT + 1.0), INK);
    }

    fn group(&mut self, x: f32, y: f32, w: f32, h: f32, title: &str) {
        let r = self.rect(x, y, w, h);
        group_box(self.ui, r, &plain(title));
    }

    fn group_pt(&mut self, x: f32, y: f32, w: f32, h: f32, title: &str) {
        let r = self.pt(x, y, w, h);
        group_box(self.ui, r, title);
    }

    fn check(&mut self, x: f32, y: f32, w: f32, h: f32, text: &str, value: &mut bool) {
        let r = self.rect(x, y, w, h);
        check_box(self.ui, r, &plain(text), value);
    }

    fn check_pt(&mut self, x: f32, y: f32, w: f32, text: &str, value: &mut bool) {
        let r = self.pt(x, y - 11.0, w, 22.0);
        check_box(self.ui, r, text, value);
    }

    fn radio(&mut self, x: f32, y: f32, w: f32, h: f32, text: &str, value: &mut u8, mine: u8) {
        let r = self.rect(x, y, w, h);
        let resp = self.ui.interact(r, self.ui.id().with(("rad", text, x as i32, y as i32)), Sense::click());
        if resp.clicked() {
            *value = mine;
        }
        let c = Pos2::new(r.left() + 7.0, r.center().y);
        let p = self.ui.painter();
        if *value == mine {
            p.circle_filled(c, 7.0, ACCENT);
            p.circle_filled(c, if resp.hovered() { 3.5 } else { 3.0 }, Color32::WHITE);
        } else {
            p.circle_filled(c, 7.0, if resp.hovered() { Color32::from_gray(243) } else { Color32::WHITE });
            p.add(egui::Shape::circle_stroke(c, 6.5, Stroke::new(1.0_f32, Color32::from_gray(135))));
        }
        p.text(Pos2::new(r.left() + 20.0, r.center().y), Align2::LEFT_CENTER, plain(text), FontId::proportional(OPT_FONT), INK);
    }

    fn combo(&mut self, x: f32, y: f32, w: f32, value: &mut u8, choices: &[&str]) {
        let r = self.rect(x, y, w, 12.0);
        combo_box(self.ui, r, ("cmb", x as i32, y as i32), value, choices);
    }

    fn combo_pt(&mut self, x: f32, y: f32, w: f32, value: &mut u8, choices: &[&str]) {
        let r = self.pt(x, y, w, 24.0);
        combo_box(self.ui, r, ("cmbp", x as i32, y as i32), value, choices);
    }

    fn slider(&mut self, x: f32, y: f32, w: f32, h: f32, value: &mut u32, range: std::ops::RangeInclusive<u32>, vertical: bool) {
        let r = self.rect(x, y, w, h);
        let (lo, hi) = (*range.start() as f32, *range.end() as f32);
        let resp = self.ui.interact(r, self.ui.id().with(("trk", x as i32, y as i32)), Sense::click_and_drag());
        let (a, b) = if vertical { (r.top() + 8.0, r.bottom() - 8.0) } else { (r.left() + 8.0, r.right() - 8.0) };
        if let Some(pos) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked()) {
            let along = if vertical { pos.y } else { pos.x };
            let t = ((along - a) / (b - a)).clamp(0.0, 1.0);
            *value = (lo + t * (hi - lo)).round() as u32;
        }
        let t = ((*value as f32 - lo) / (hi - lo).max(1.0)).clamp(0.0, 1.0);
        let at = a + t * (b - a);
        let p = self.ui.painter();
        let (track, done, c) = if vertical {
            let cx = r.left() + 9.0;
            (Rect::from_min_max(Pos2::new(cx - 2.0, a), Pos2::new(cx + 2.0, b)), Rect::from_min_max(Pos2::new(cx - 2.0, a), Pos2::new(cx + 2.0, at)), Pos2::new(cx, at))
        } else {
            let cy = r.top() + 9.0;
            (Rect::from_min_max(Pos2::new(a, cy - 2.0), Pos2::new(b, cy + 2.0)), Rect::from_min_max(Pos2::new(a, cy - 2.0), Pos2::new(at, cy + 2.0)), Pos2::new(at, cy))
        };
        p.rect_filled(track, 2.0, Color32::from_gray(160));
        p.rect_filled(done, 2.0, ACCENT);
        p.circle_filled(c, 8.0, Color32::WHITE);
        p.add(egui::Shape::circle_stroke(c, 8.0, Stroke::new(1.0_f32, Color32::from_gray(205))));
        p.circle_filled(c, if resp.hovered() || resp.dragged() { 5.0 } else { 4.0 }, ACCENT);
    }

    fn button(&mut self, x: f32, y: f32, w: f32, h: f32, text: &str) -> bool {
        classic_button(self.ui, self.rect(x, y, w, h), &plain(text), false)
    }

    fn spin(&mut self, x: f32, y: f32, w: f32, value: &mut u32, range: std::ops::RangeInclusive<u32>) {
        let r = self.pt(x, y, w, 24.0);
        let id = self.ui.id().with(("spin", x as i32, y as i32));
        let p = self.ui.painter();
        p.rect_filled(r, 3.0, Color32::WHITE);
        p.rect_stroke(r, 3.0, Stroke::new(1.0_f32, Color32::from_gray(208)), egui::StrokeKind::Inside);
        p.line_segment([Pos2::new(r.left() + 3.0, r.bottom() - 0.5), Pos2::new(r.right() - 3.0, r.bottom() - 0.5)], Stroke::new(1.0_f32, Color32::from_gray(140)));
        let arrows = Rect::from_min_max(Pos2::new(r.right() - 16.0, r.top() + 2.0), Pos2::new(r.right() - 2.0, r.bottom() - 2.0));
        let field = Rect::from_min_max(Pos2::new(r.left() + 2.0, r.top() + 2.0), Pos2::new(arrows.left() - 1.0, r.bottom() - 2.0));
        let mut child = self.ui.new_child(egui::UiBuilder::new().max_rect(field));
        child.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        child.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
        child.visuals_mut().widgets.hovered.weak_bg_fill = Color32::TRANSPARENT;
        child.visuals_mut().widgets.hovered.bg_stroke = Stroke::NONE;
        child.add_sized(field.size(), egui::DragValue::new(value).range(range.clone()).speed(0.2));
        for (k, up) in [(0, true), (1, false)] {
            let half = Rect::from_min_size(Pos2::new(arrows.left(), arrows.top() + k as f32 * arrows.height() / 2.0), Vec2::new(arrows.width(), arrows.height() / 2.0));
            let resp = self.ui.interact(half, id.with(k), Sense::click());
            let p = self.ui.painter();
            if resp.hovered() {
                p.rect_filled(half, 2.0, Color32::from_gray(232));
            }
            let c = half.center();
            let tri = if up { vec![c + Vec2::new(-3.5, 2.0), c + Vec2::new(3.5, 2.0), c + Vec2::new(0.0, -2.0)] } else { vec![c + Vec2::new(-3.5, -2.0), c + Vec2::new(3.5, -2.0), c + Vec2::new(0.0, 2.0)] };
            p.add(egui::Shape::convex_polygon(tri, Color32::from_gray(40), Stroke::NONE));
            if resp.clicked() {
                *value = if up { (*value + 1).min(*range.end()) } else { value.saturating_sub(1).max(*range.start()) };
            }
        }
    }

    fn color(&mut self, x: f32, y: f32, w: f32, value: &mut [u8; 3]) {
        let r = self.pt(x, y, w, 26.0);
        let id = self.ui.id().with(("color", x as i32, y as i32));
        let resp = self.ui.interact(r, id, Sense::click());
        let p = self.ui.painter();
        p.rect_filled(r, 4.0, if resp.hovered() { Color32::from_gray(246) } else { Color32::from_gray(253) });
        p.rect_stroke(r, 4.0, Stroke::new(1.0_f32, Color32::from_gray(208)), egui::StrokeKind::Inside);
        let sw = Rect::from_center_size(r.center(), Vec2::splat(18.0));
        p.rect_filled(sw, 0.0, Color32::from_rgb(value[0], value[1], value[2]));
        p.rect_stroke(sw, 0.0, Stroke::new(1.0_f32, Color32::from_gray(150)), egui::StrokeKind::Inside);
        let popup = id.with("popup");
        if resp.clicked() {
            self.ui.memory_mut(|m| m.toggle_popup(popup));
        }
        egui::popup::popup_below_widget(self.ui, popup, &resp, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
            let mut c = Color32::from_rgb(value[0], value[1], value[2]);
            if egui::widgets::color_picker::color_picker_color32(ui, &mut c, egui::widgets::color_picker::Alpha::Opaque) {
                *value = [c.r(), c.g(), c.b()];
            }
        });
    }

    fn font(&mut self, x: f32, y: f32, w: f32, value: &mut String) {
        let r = self.pt(x, y, w, 26.0);
        let id = self.ui.id().with(("font", x as i32, y as i32));
        let resp = self.ui.interact(r, id, Sense::click());
        let p = self.ui.painter();
        p.rect_filled(r, 4.0, if resp.hovered() { Color32::from_gray(246) } else { Color32::from_gray(253) });
        p.rect_stroke(r, 4.0, Stroke::new(1.0_f32, Color32::from_gray(208)), egui::StrokeKind::Inside);
        p.text(r.center(), Align2::CENTER_CENTER, value.as_str(), label_font(value, OPT_FONT + 1.0), INK);
        let popup = id.with("popup");
        if resp.clicked() {
            self.ui.memory_mut(|m| m.toggle_popup(popup));
        }
        egui::popup::popup_below_widget(self.ui, popup, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            ui.set_min_width(r.width());
            for f in label_fonts() {
                if ui.selectable_label(value == f, egui::RichText::new(f).font(label_font(f, OPT_FONT + 1.0))).clicked() {
                    *value = f.clone();
                }
            }
        });
    }
}

fn group_box(ui: &mut egui::Ui, r: Rect, title: &str) {
    let p = ui.painter();
    let top = r.top() + 7.0;
    let frame = Rect::from_min_max(Pos2::new(r.left(), top), r.max);
    p.rect_stroke(frame, 0.0, Stroke::new(1.0_f32, Color32::from_gray(220)), egui::StrokeKind::Inside);
    if !title.is_empty() {
        let galley = p.layout_no_wrap(title.to_string(), FontId::proportional(OPT_FONT + 1.0), INK);
        let tr = Rect::from_min_size(Pos2::new(r.left() + 8.0, top - galley.size().y / 2.0), galley.size() + Vec2::new(8.0, 0.0));
        p.rect_filled(tr, 0.0, FACE);
        p.galley(Pos2::new(tr.left() + 4.0, tr.top()), galley, INK);
    }
}

fn check_box(ui: &mut egui::Ui, r: Rect, text: &str, value: &mut bool) {
    let resp = ui.interact(r, ui.id().with(("chk", text, r.min.x as i32, r.min.y as i32)), Sense::click());
    if resp.clicked() {
        *value ^= true;
    }
    let b = Rect::from_min_size(Pos2::new(r.left(), r.center().y - 8.0), Vec2::splat(16.0));
    let p = ui.painter();
    if *value {
        p.rect_filled(b, 3.0, if resp.hovered() { Color32::from_rgb(25, 117, 197) } else { ACCENT });
        let c = b.center();
        p.add(egui::Shape::line(vec![c + Vec2::new(-4.0, 0.0), c + Vec2::new(-1.5, 2.8), c + Vec2::new(4.0, -3.0)], Stroke::new(1.4_f32, Color32::WHITE)));
    } else {
        p.rect_filled(b, 3.0, if resp.hovered() { Color32::from_gray(243) } else { Color32::WHITE });
        p.rect_stroke(b, 3.0, Stroke::new(1.0_f32, Color32::from_gray(135)), egui::StrokeKind::Inside);
    }
    p.text(Pos2::new(b.right() + 8.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(OPT_FONT + 1.0), INK);
}

fn combo_box(ui: &mut egui::Ui, r: Rect, salt: impl std::hash::Hash, value: &mut u8, choices: &[&str]) {
    let id = ui.id().with(salt);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
    egui::ComboBox::from_id_salt(id).width(r.width() - 4.0).selected_text(choices.get(*value as usize).copied().unwrap_or("")).show_ui(&mut child, |ui| {
        for (k, c) in choices.iter().enumerate() {
            ui.selectable_value(value, k as u8, *c);
        }
    });
}

pub(super) fn classic_button(ui: &mut egui::Ui, r: Rect, text: &str, default: bool) -> bool {
    let resp = ui.interact(r, ui.id().with(("btn", text, r.min.x as i32, r.min.y as i32)), Sense::click());
    let p = ui.painter();
    let down = resp.is_pointer_button_down_on();
    if default {
        let fill = if down { Color32::from_rgb(0, 84, 160) } else if resp.hovered() { Color32::from_rgb(25, 117, 197) } else { ACCENT };
        p.rect_filled(r, 4.0, fill);
        p.text(r.center(), Align2::CENTER_CENTER, text, FontId::proportional(OPT_FONT + 1.0), Color32::WHITE);
    } else {
        let fill = if down { Color32::from_gray(240) } else if resp.hovered() { Color32::from_gray(246) } else { Color32::from_gray(253) };
        p.rect_filled(r, 4.0, fill);
        p.rect_stroke(r, 4.0, Stroke::new(1.0_f32, Color32::from_gray(208)), egui::StrokeKind::Inside);
        p.text(r.center(), Align2::CENTER_CENTER, text, FontId::proportional(OPT_FONT + 1.0), if down { Color32::from_gray(96) } else { INK });
    }
    resp.clicked()
}

impl App {
    pub(super) fn open_options(&mut self) {
        let from_viewer = self.mode != Mode::Browser;
        self.dialog = Dialog::Options(OptionsState { draft: Box::new(self.settings.clone()), tab: 0, from_viewer });
    }

    pub(super) fn apply_options(&mut self, new: Settings) {
        let old = std::mem::replace(&mut self.settings, new);
        self.columns_fitted = 0;
        let s = &self.settings;
        if (old.thumb_w, old.thumb_h, old.thumb_border) != (s.thumb_w, s.thumb_h, s.thumb_border) {
            self.thumbs.clear();
            self.loader.new_generation();
        }
        if (old.show_hidden, old.images_only) != (s.show_hidden, s.images_only) {
            self.shell_kids.clear();
            self.reload_listing(self.focused_path());
        }
    }

    pub(super) fn options_window(&mut self, ctx: &egui::Context) -> (bool, Option<Settings>, Option<Result<Vec<String>, String>>) {
        let Dialog::Options(state) = &mut self.dialog else { return (false, None, None) };
        let pages: Vec<usize> = if state.from_viewer { (3..6).collect() } else { (0..6).collect() };
        state.tab = state.tab.min(pages.len() - 1);
        let mut close = false;
        let mut apply = None;
        let mut association_result: Option<Result<Vec<String>, String>> = None;
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let size = Vec2::new(PAGE_W + 16.0, PAGE_H + 64.0);
        classic_window(ctx, "Options", size, |ui, closed| {
            if closed || escape {
                close = true;
            }
            let top = ui.cursor().min;
            let widths: Vec<f32> = pages.iter().map(|&pi| ui.fonts(|f| f.layout_no_wrap(PAGES[pi].0.to_string(), FontId::proportional(OPT_FONT), INK).size().x) + 16.0).collect();
            let avail = PAGE_W;
            let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
            let mut used = 0.0;
            for (k, w) in widths.iter().enumerate() {
                if used + w > avail && !rows.last().unwrap().is_empty() {
                    rows.push(Vec::new());
                    used = 0.0;
                }
                rows.last_mut().unwrap().push(k);
                used += w;
            }
            let multi = rows.len() > 1;
            if let Some(sel) = rows.iter().position(|r| r.contains(&state.tab)) {
                let chosen = rows.remove(sel);
                rows.push(chosen);
            }
            let row_h = 19.0;
            let strip_y = top.y + 4.0;
            let strip_h = row_h * rows.len() as f32;
            let page_rect = Rect::from_min_size(Pos2::new(top.x + 6.0, strip_y + strip_h + 2.0), Vec2::new(PAGE_W + 4.0, PAGE_H + 4.0));
            ui.painter().rect_filled(page_rect, 0.0, FACE);
            ui.painter().rect_stroke(page_rect, 0.0, Stroke::new(1.0_f32, Color32::from_gray(208)), egui::StrokeKind::Inside);
            for (ri, row) in rows.iter().enumerate() {
                let sum: f32 = row.iter().map(|&k| widths[k]).sum();
                let extra = if multi { (avail - sum) / row.len() as f32 } else { 0.0 };
                let mut x = top.x + 8.0;
                let y = strip_y + row_h * ri as f32;
                for &k in row {
                    let w = widths[k] + extra;
                    let name = PAGES[pages[k]].0;
                    let on = state.tab == k;
                    let tr = if on { Rect::from_min_size(Pos2::new(x - 2.0, y), Vec2::new(w + 4.0, row_h + 3.0)) } else { Rect::from_min_size(Pos2::new(x, y + 2.0), Vec2::new(w, row_h)) };
                    let resp = ui.interact(tr, ui.id().with(("tab", k)), Sense::click());
                    if resp.clicked() {
                        state.tab = k;
                    }
                    let p = ui.painter();
                    if on {
                        let t = tr.expand2(Vec2::new(0.0, 1.0));
                        p.rect_filled(t, 0.0, FACE);
                        p.line_segment([t.left_bottom(), t.left_top()], Stroke::new(1.0_f32, Color32::from_gray(208)));
                        p.line_segment([t.left_top(), t.right_top()], Stroke::new(1.0_f32, Color32::from_gray(208)));
                        p.line_segment([t.right_top(), t.right_bottom()], Stroke::new(1.0_f32, Color32::from_gray(208)));
                        let u = Rect::from_center_size(Pos2::new(t.center().x, t.bottom() - 4.0), Vec2::new((widths[k] - 18.0).max(10.0), 3.0));
                        p.rect_filled(u, 1.5, ACCENT);
                    } else if resp.hovered() {
                        p.rect_filled(tr.shrink(1.0), 4.0, Color32::from_gray(229));
                    }
                    p.text(tr.center() - Vec2::new(0.0, if on { 1.0 } else { 0.0 }), Align2::CENTER_CENTER, name, FontId::proportional(OPT_FONT + 0.5), if on { INK } else { Color32::from_gray(70) });
                    x += w;
                }
            }
            let origin = page_rect.min + Vec2::splat(2.0);
            let page_index = pages[state.tab];
            let mut page = Page { ui, origin };
            let s = &mut *state.draft;
            match page_index {
                0 => browser_page(&mut page, s),
                1 => file_list_page(&mut page, s),
                2 => thumbnails_page(&mut page, s),
                3 => viewer_page(&mut page, s),
                4 => filing_page(&mut page, s),
                _ => {
                    if misc_page(&mut page, s) {
                        // The Options window closes so the result dialog can take
                        // focus; a popup over it would be buried and easy to miss.
                        association_result = Some(crate::shell::set_file_associations());
                        close = true;
                    }
                }
            }
            let ui = page.ui;
            let by = page_rect.bottom() + 8.0;
            let bw = 75.0;
            let right = page_rect.right();
            if classic_button(ui, Rect::from_min_size(Pos2::new(right - 3.0 * bw - 12.0, by), Vec2::new(bw, 23.0)), "OK", true) {
                apply = Some((*state.draft).clone());
                close = true;
            }
            if classic_button(ui, Rect::from_min_size(Pos2::new(right - 2.0 * bw - 6.0, by), Vec2::new(bw, 23.0)), "Cancel", false) {
                close = true;
            }
            if classic_button(ui, Rect::from_min_size(Pos2::new(right - bw, by), Vec2::new(bw, 23.0)), "Apply", false) {
                apply = Some((*state.draft).clone());
            }
            ui.allocate_rect(Rect::from_min_max(top, Pos2::new(right + 6.0, by + 29.0)), Sense::hover());
        });
        (close, apply, association_result)
    }
}

fn browser_page(p: &mut Page, s: &mut Settings) {
    p.group(14.0, 14.0, 123.0, 123.0, "&Interface");
    p.check(24.0, 28.0, 100.0, 12.0, "Show &Toolbar", &mut s.show_toolbar);
    p.check(24.0, 43.0, 100.0, 12.0, "Show Status &Bar", &mut s.show_status);
    p.check(24.0, 58.0, 100.0, 12.0, "Show &Menu", &mut s.show_menu);
    p.check(24.0, 73.0, 110.0, 12.0, "Sh&ow Path Box", &mut s.show_pathbox);
    p.check(24.0, 88.0, 100.0, 12.0, "Show &Folder Tree", &mut s.show_tree);
    p.check(24.0, 103.0, 100.0, 12.0, "Show Short&cuts", &mut s.show_shortcuts);
    p.check(24.0, 118.0, 100.0, 12.0, "Show &Preview", &mut s.show_preview);
    p.check(24.0, 145.0, 130.0, 16.0, "&Hide preview in thumbnail mode", &mut s.hide_preview_in_thumbs);
    p.group(154.0, 14.0, 129.0, 63.0, "&Window size and position");
    p.radio(164.0, 27.0, 110.0, 12.0, "Save window size", &mut s.window_save, 0);
    p.radio(164.0, 43.0, 115.0, 12.0, "Save window size and position", &mut s.window_save, 1);
    p.radio(164.0, 59.0, 110.0, 12.0, "Don't save size or position", &mut s.window_save, 2);
    p.check(163.0, 84.0, 110.0, 16.0, "Start in previous &folder", &mut s.remember_dir);
    p.check(163.0, 101.0, 125.0, 16.0, "&Display version && path in title bar", &mut s.title_path);
}

fn file_list_page(p: &mut Page, s: &mut Settings) {
    p.group(8.0, 3.0, 93.0, 57.0, "Visible items");
    p.check(16.0, 13.0, 84.0, 12.0, "Hide non-&images", &mut s.images_only);
    p.check(16.0, 28.0, 84.0, 12.0, "Show &hidden files", &mut s.show_hidden);
    p.check(16.0, 43.0, 84.0, 12.0, "Show local drives", &mut s.show_drives);
    p.group(8.0, 63.0, 93.0, 101.0, "Display");
    p.check(16.0, 75.0, 84.0, 12.0, "&Use system icons", &mut s.system_icons);
    p.check(16.0, 89.0, 84.0, 12.0, "Column auto-&width", &mut s.column_autowidth);
    p.check(16.0, 103.0, 84.0, 12.0, "Show &gridlines", &mut s.gridlines);
    p.check(16.0, 117.0, 84.0, 12.0, "&Full row select", &mut s.full_row_select);
    p.text(20.0, 135.0, "High&light image files:");
    p.combo(15.0, 145.0, 79.0, &mut s.hilite_mode, &["None", "Single colour", "Multi-colour"]);
    p.group(110.0, 3.0, 182.0, 50.0, "&Reading image information");
    p.combo(120.0, 18.0, 165.0, &mut s.read_info, &["Always", "Details view only", "Never"]);
    p.check(126.0, 34.0, 100.0, 14.0, "&Cache in descript.ion", &mut s.cache_info);
    p.group(110.0, 55.0, 182.0, 50.0, "&Preview");
    p.check(124.0, 65.0, 48.0, 16.0, "&Automatic", &mut s.auto_preview);
    p.text(174.0, 68.0, "&Delay:");
    p.slider(196.0, 65.0, 87.0, 12.0, &mut s.preview_delay_ms, 0..=1000, false);
    p.text(132.0, 87.0, "Si&ze:");
    p.combo(157.0, 85.0, 57.0, &mut s.preview_size, &["Auto", "100%", "50%", "25%", "1/8"]);
    p.group(110.0, 108.0, 182.0, 56.0, "Auto/quick refresh");
    p.check(123.0, 120.0, 90.0, 10.0, "&Enable auto-refresh", &mut s.auto_refresh);
    p.check(123.0, 131.0, 120.0, 14.0, "Au&tomatically select new files", &mut s.auto_select_new);
    p.combo(135.0, 146.0, 139.0, &mut s.refresh_kind, &["Quick refresh", "Full refresh"]);
}

fn thumbnails_page(p: &mut Page, s: &mut Settings) {
    p.group_pt(8.0, 4.0, 434.0, 50.0, "Custom thumbnail size");
    p.label_pt(20.0, 34.0, "Width");
    p.spin(66.0, 22.0, 64.0, &mut s.thumb_w, 32..=512);
    p.label_pt(170.0, 34.0, "Height");
    p.spin(222.0, 22.0, 64.0, &mut s.thumb_h, 32..=512);

    p.group_pt(8.0, 62.0, 212.0, 112.0, "Thumbnail");
    p.check_pt(20.0, 86.0, 180.0, "Use shadow", &mut s.thumb_shadow);
    p.label_pt(20.0, 118.0, "Border size");
    p.spin(100.0, 106.0, 52.0, &mut s.thumb_border, 0..=20);
    p.color(158.0, 105.0, 52.0, &mut s.thumb_border_color);
    p.label_pt(20.0, 150.0, "Margin");
    p.spin(100.0, 138.0, 52.0, &mut s.thumb_margin, 0..=60);

    p.group_pt(230.0, 62.0, 212.0, 112.0, "Thumbnail cell");
    p.check_pt(242.0, 90.0, 110.0, "Background", &mut s.cell_bg_on);
    p.color(366.0, 77.0, 64.0, &mut s.cell_bg);
    p.check_pt(242.0, 120.0, 110.0, "Border", &mut s.cell_border_on);
    p.color(366.0, 107.0, 64.0, &mut s.cell_border);
    p.label_pt(242.0, 152.0, "Spacing");
    p.spin(300.0, 140.0, 52.0, &mut s.cell_spacing, 0..=40);

    p.check_pt(8.0, 192.0, 220.0, "Spacing between labels", &mut s.label_spacing);
    p.label_pt(8.0, 222.0, "Image alignment");
    p.combo_pt(118.0, 210.0, 96.0, &mut s.image_align, &["Top", "Center", "Bottom"]);
    p.label_pt(8.0, 254.0, "Label alignment");
    p.combo_pt(118.0, 242.0, 96.0, &mut s.label_align, &["Left", "Center", "Right"]);
    p.font(226.0, 240.0, 110.0, &mut s.label_font);
}

fn viewer_page(p: &mut Page, s: &mut Settings) {
    p.group(12.0, 5.0, 131.0, 67.0, "Show/Hide");
    p.check(21.0, 14.0, 100.0, 12.0, "Show &toolbar", &mut s.viewer_toolbar);
    p.check(21.0, 28.0, 100.0, 12.0, "Show status &bar", &mut s.viewer_status);
    p.check(21.0, 42.0, 100.0, 12.0, "Show &menu", &mut s.viewer_menu);
    p.check(21.0, 56.0, 110.0, 12.0, "Show full image file &path", &mut s.full_path);
    p.group(160.0, 6.0, 128.0, 52.0, "Window Attributes");
    p.check(168.0, 14.0, 100.0, 12.0, "A&lways on top", &mut s.always_on_top);
    p.check(168.0, 28.0, 100.0, 12.0, "&Full-screen", &mut s.start_full_screen);
    p.check(168.0, 42.0, 118.0, 12.0, "&Hide mouse cursor in full-screen", &mut s.hide_cursor_full);
    p.check(168.0, 60.0, 120.0, 12.0, "Show gaps between pages (PDF)", &mut s.pdf_show_gaps);
    p.group(12.0, 75.0, 131.0, 62.0, "&Auto window size");
    p.check(21.0, 86.0, 118.0, 11.0, "Change &window size to fit image", &mut s.auto_size_window);
    p.check(21.0, 104.0, 118.0, 10.0, "&Center window when auto-sizing", &mut s.center_window);
    p.check(21.0, 121.0, 118.0, 10.0, "S&nap cursor to buttons", &mut s.snap_cursor);
    p.group(160.0, 75.0, 127.0, 62.0, "Auto image size");
    p.check(167.0, 86.0, 112.0, 12.0, "Shrin&k to fit window/screen", &mut s.auto_shrink);
    p.check(167.0, 103.0, 115.0, 12.0, "&Enlarge to fit window/screen", &mut s.auto_zoom);
    p.check(167.0, 120.0, 110.0, 12.0, "Auto reset zoom to 100%", &mut s.reset_zoom);
    p.check(21.0, 144.0, 110.0, 17.0, "&View all images in folder", &mut s.view_all_in_folder);
    p.check(167.0, 144.0, 100.0, 17.0, "Exit after delete/move", &mut s.exit_after_delete);
}

fn filing_page(p: &mut Page, s: &mut Settings) {
    p.group(14.0, 5.0, 117.0, 47.0, "&File delete");
    let mut no_confirm = !s.confirm_delete;
    p.check(23.0, 16.0, 90.0, 17.0, "No &confirmation", &mut no_confirm);
    s.confirm_delete = !no_confirm;
    p.check(23.0, 32.0, 100.0, 17.0, "Don't &use recycle bin", &mut s.no_recycle);
    p.group(15.0, 58.0, 115.0, 48.0, "&Move/Copy duplicate files");
    p.combo(24.0, 71.0, 93.0, &mut s.duplicates, &["Ask", "Replace", "Skip", "Rename"]);
    p.check(33.0, 90.0, 90.0, 11.0, "Skip when &identical", &mut s.skip_identical);
    p.group(149.0, 5.0, 134.0, 47.0, "D&escription Files");
    p.check(162.0, 16.0, 100.0, 17.0, "Set &hidden attribute", &mut s.descript_hidden);
    p.check(162.0, 32.0, 110.0, 17.0, "OEM (DOS) conversion", &mut s.descript_oem);
}

fn misc_page(p: &mut Page, s: &mut Settings) -> bool {
    p.group(18.0, 8.0, 115.0, 56.0, "Launch behavio&r");
    p.radio(26.0, 21.0, 100.0, 10.0, "Single window", &mut s.startup_files, 0);
    p.radio(26.0, 35.0, 100.0, 10.0, "New window", &mut s.startup_files, 2);
    p.group(173.0, 8.0, 104.0, 56.0, "&Dropped files");
    p.radio(182.0, 21.0, 90.0, 10.0, "Replace images in list", &mut s.dropped_files, 0);
    p.radio(182.0, 35.0, 90.0, 10.0, "Add images to list", &mut s.dropped_files, 1);
    p.check(26.0, 74.0, 130.0, 10.0, "&Use Device-dependent bitmaps", &mut s.ddb);
    p.check(26.0, 91.0, 130.0, 10.0, "Disable GIF &animation", &mut s.no_gif_animation);
    p.check(26.0, 108.0, 130.0, 10.0, "Display &print setup before printing", &mut s.print_setup_first);
    p.check(182.0, 74.0, 60.0, 10.0, "&Tool tips", &mut s.tooltips);
    p.check(182.0, 91.0, 60.0, 10.0, "&Info tips", &mut s.infotips);
    #[cfg(windows)]
    {
        if p.button(26.0, 141.0, 98.0, 17.0, "&Change Image Editor...") {
            if let Some(editor) = super::actions::pick_image_editor(s.external_editor.as_deref()) {
                s.external_editor = Some(editor);
            }
        }
        let editor = s.external_editor.as_deref()
            .map(|path| path.to_string_lossy())
            .unwrap_or_else(|| "No image editor selected".into());
        let rect = p.rect(26.0, 124.0, 250.0, 14.0);
        p.ui.put(rect, egui::Label::new(egui::RichText::new(editor.as_ref())
            .size(OPT_FONT).color(INK)).truncate()).on_hover_text(editor.as_ref());
    }
    p.button(181.0, 141.0, 95.0, 17.0, "Set &File Associations...")
}

pub(super) fn classic_window(ctx: &egui::Context, title: &str, size: Vec2, body: impl FnOnce(&mut egui::Ui, bool)) {
    let center = ctx.screen_rect().center() + super::dialogs::dragged_by(ctx, title);
    let shown = egui::Window::new(title)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .pivot(Align2::CENTER_CENTER)
        .current_pos(center)
        .frame(
            egui::Frame::new()
                .fill(FACE)
                .stroke(Stroke::new(1.0_f32, Color32::from_gray(172)))
                .corner_radius(egui::CornerRadius::same(7))
                .shadow(egui::Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(70) }),
        )
        .show(ctx, |ui| {
            let start = ui.cursor().min;
            let bar = Rect::from_min_size(start, Vec2::new(size.x + 8.0, 32.0));
            let grab = ui.allocate_rect(bar, Sense::drag());
            super::dialogs::drag_title(ctx, title, &grab);
            let ink = match super::dialogs::dark_title(ctx) {
                Some((fill, ink)) => {
                    ui.painter().rect_filled(bar, egui::CornerRadius { nw: 7, ne: 7, ..Default::default() }, fill);
                    ink
                }
                None => INK,
            };
            ui.painter().text(Pos2::new(bar.left() + 14.0, bar.center().y), Align2::LEFT_CENTER, title, FontId::proportional(13.0), ink);
            let close = Rect::from_min_size(Pos2::new(bar.right() - 46.0, bar.top()), Vec2::new(46.0, bar.height()));
            let closed = super::dialogs::close_box(ui, close, ui.id().with(("close", title)));
            egui::Frame::new().inner_margin(egui::Margin { left: 4, right: 4, top: 0, bottom: 6 }).show(ui, |ui| body(ui, closed));
        });
    super::dialogs::keep_on_top(ctx, shown);
}

