
use super::*;
use crate::shellns::{self, ShellItem};
use egui::{Align, FontId, Key, Sense};

const TREE_ROW: f32 = 18.0;
const TREE_INDENT: f32 = 19.0;
const NAME_FONT: f32 = 12.5;
const ROOT: &str = "";

struct TreeRow {
    key: String,
    parent: Option<String>,
    name: String,
    path: Option<PathBuf>,
    depth: usize,
    last: bool,
    open: bool,
    has_children: bool,
    carry: Vec<bool>,
}

fn norm(p: &Path) -> String {
    p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase()
}

fn is_within(folder: &str, ancestor: &str) -> bool {
    folder == ancestor || folder.starts_with(&format!("{ancestor}\\")) || folder.starts_with(&format!("{ancestor}/"))
}

impl App {
    fn tree_kids(&mut self, ctx: &egui::Context, key: &str, pidl: &[u8]) -> Vec<ShellItem> {
        if let Some(k) = self.shell_kids.get(key) {
            return k.clone();
        }
        let mut kids = shellns::children(pidl, self.settings.show_hidden);
        for k in &mut kids {
            if let Some(icon) = k.icon.take() {
                let tex = ctx.load_texture(format!("shell:{}", k.key), to_color_image(&icon), egui::TextureOptions::LINEAR);
                self.shell_icons.insert(k.key.clone(), tex);
            }
        }
        self.shell_kids.insert(key.to_string(), kids.clone());
        kids
    }

    fn tree_item(&self, key: &str) -> Option<&ShellItem> {
        self.shell_kids.values().flat_map(|v| v.iter()).find(|i| i.key == key)
    }

    fn reveal_in_tree(&mut self, ctx: &egui::Context) {
        let target = norm(&self.folder);
        if let Some(sel) = self.tree_sel.clone() {
            if self.tree_item(&sel).and_then(|i| i.path.as_ref()).is_some_and(|p| norm(p) == target) {
                return;
            }
        }
        let mut best: Option<(Vec<String>, ShellItem, usize)> = None;
        let mut consider = |chain: Vec<String>, item: &ShellItem| {
            if let Some(p) = &item.path {
                let n = norm(p);
                if is_within(&target, &n) && best.as_ref().map_or(true, |b| n.len() > b.2) {
                    best = Some((chain, item.clone(), n.len()));
                }
            }
        };
        let roots = self.tree_kids(ctx, ROOT, &shellns::desktop_pidl());
        for r in &roots {
            consider(Vec::new(), r);
        }
        if let Some(pc) = roots.iter().find(|r| r.key == shellns::THIS_PC).cloned() {
            for d in self.tree_kids(ctx, &pc.key, &pc.pidl) {
                consider(vec![pc.key.clone()], &d);
            }
        }
        let Some((mut chain, mut cur, _)) = best else { return };
        loop {
            if cur.path.as_ref().is_some_and(|p| norm(p) == target) {
                break;
            }
            let kids = self.tree_kids(ctx, &cur.key, &cur.pidl);
            let next = kids
                .iter()
                .filter(|k| k.path.as_ref().is_some_and(|p| is_within(&target, &norm(p))))
                .max_by_key(|k| k.path.as_ref().map(|p| norm(p).len()).unwrap_or(0))
                .cloned();
            match next {
                Some(n) => {
                    chain.push(cur.key.clone());
                    cur = n;
                }
                None => break,
            }
        }
        for k in chain {
            self.tree_open.insert(k);
        }
        self.tree_sel = Some(cur.key);
        self.tree_scroll = true;
    }

    fn tree_rows(&mut self, ctx: &egui::Context, parent: &str, pidl: &[u8], depth: usize, carry: &mut Vec<bool>, out: &mut Vec<TreeRow>) {
        let kids = self.tree_kids(ctx, parent, pidl);
        let n = kids.len();
        for (i, k) in kids.into_iter().enumerate() {
            let last = i + 1 == n;
            let open = self.tree_open.contains(&k.key);
            out.push(TreeRow {
                key: k.key.clone(),
                parent: (parent != ROOT).then(|| parent.to_string()),
                name: k.name.clone(),
                path: k.path.clone(),
                depth,
                last,
                open,
                has_children: k.has_children,
                carry: carry.clone(),
            });
            if open {
                carry.push(!last);
                self.tree_rows(ctx, &k.key, &k.pidl, depth + 1, carry, out);
                carry.pop();
            }
        }
    }

    fn tree_select(&mut self, row: &TreeRow) {
        self.tree_sel = Some(row.key.clone());
        self.tree_scroll = true;
        if let Some(p) = &row.path {
            if norm(p) != norm(&self.folder) {
                self.open_folder(p.clone());
            }
        }
    }

    fn tree_toggle(&mut self, key: &str) {
        if !self.tree_open.remove(key) {
            self.tree_open.insert(key.to_string());
        }
    }

    fn tree_keys(&mut self, ctx: &egui::Context, rows: &[TreeRow]) {
        if !self.tree_focus || ctx.wants_keyboard_input() || !matches!(self.dialog, Dialog::None) || ctx.input(|i| i.modifiers.command || i.modifiers.alt) {
            return;
        }
        let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
        let Some(cur) = self.tree_sel.as_ref().and_then(|s| rows.iter().position(|r| &r.key == s)).or((!rows.is_empty()).then_some(0)) else { return };
        let row = &rows[cur];
        let mut target = None;
        if pressed(Key::ArrowDown) {
            target = Some((cur + 1).min(rows.len() - 1));
        }
        if pressed(Key::ArrowUp) {
            target = Some(cur.saturating_sub(1));
        }
        if pressed(Key::Home) {
            target = Some(0);
        }
        if pressed(Key::End) {
            target = Some(rows.len() - 1);
        }
        if pressed(Key::PageDown) {
            target = Some((cur + 15).min(rows.len() - 1));
        }
        if pressed(Key::PageUp) {
            target = Some(cur.saturating_sub(15));
        }
        if pressed(Key::ArrowRight) {
            if row.has_children && !row.open {
                self.tree_open.insert(row.key.clone());
            } else if row.open && cur + 1 < rows.len() {
                target = Some(cur + 1);
            }
        }
        if pressed(Key::ArrowLeft) {
            if row.open {
                self.tree_open.remove(&row.key);
            } else if let Some(p) = &row.parent {
                target = rows.iter().position(|r| &r.key == p);
            }
        }
        if pressed(Key::Enter) && row.has_children {
            self.tree_toggle(&row.key);
        }
        if let Some(t) = target {
            if t != cur || self.tree_sel.is_none() {
                self.tree_select(&rows[t]);
            }
        }
    }

    pub(super) fn folder_tree(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let r = ui.available_rect_before_wrap();
        ui.painter().rect_filled(r, 0.0, WELL);
        bevel(ui.painter(), r, true);
        if self.tree_reveal.take().is_some() || self.tree_sel.is_none() {
            self.reveal_in_tree(&ctx);
        }
        let mut rows = Vec::new();
        self.tree_rows(&ctx, ROOT, &shellns::desktop_pidl(), 0, &mut Vec::new(), &mut rows);
        self.tree_keys(&ctx, &rows);
        rows.clear();
        self.tree_rows(&ctx, ROOT, &shellns::desktop_pidl(), 0, &mut Vec::new(), &mut rows);

        let inner = r.shrink(2.0);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(Align::Min)));
        child.set_clip_rect(inner);
        let mut toggle = None;
        let mut select = None;
        let focused = self.tree_focus;
        let scroll = std::mem::take(&mut self.tree_scroll);
        egui::ScrollArea::both().auto_shrink([false, false]).id_salt("tree").show(&mut child, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let font = FontId::proportional(NAME_FONT);
            let widest = rows.iter().map(|row| (row.depth as f32 + 1.0) * TREE_INDENT + ui.fonts(|f| f.layout_no_wrap(row.name.clone(), font.clone(), INK).size().x) + 34.0).fold(ui.available_width(), f32::max);
            let left = ui.min_rect().left();
            for (ri, row) in rows.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(widest, TREE_ROW), Sense::click());
                let selected = self.tree_sel.as_deref() == Some(row.key.as_str());
                if selected && scroll {
                    ui.scroll_to_rect(Rect::from_min_size(Pos2::new(left, rect.top()), Vec2::new(1.0, rect.height())), Some(Align::Center));
                }
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let p = ui.painter();
                let base = rect.left() + 3.0;
                let mid = rect.center().y;
                let full = Rect::from_min_max(Pos2::new(left, rect.top()), Pos2::new(left + widest.max(ui.clip_rect().width()), rect.bottom()));
                if selected {
                    p.rect_filled(full, 0.0, if focused { highlight() } else { Color32::from_gray(217) });
                } else if resp.hovered() {
                    p.rect_filled(full, 0.0, HOVER);
                }
                let cx = base + row.depth as f32 * TREE_INDENT + TREE_INDENT / 2.0;
                let icon_x = base + (row.depth as f32 + 1.0) * TREE_INDENT;
                let mut box_rect = None;
                if row.has_children {
                    let b = Rect::from_center_size(Pos2::new(cx, mid), Vec2::splat(10.0));
                    let arrow = if selected && focused { highlight_text() } else { Color32::from_gray(110) };
                    let pts = if row.open {
                        [Pos2::new(cx - 4.0, mid - 2.0), Pos2::new(cx, mid + 2.0), Pos2::new(cx + 4.0, mid - 2.0)]
                    } else {
                        [Pos2::new(cx - 2.0, mid - 4.0), Pos2::new(cx + 2.0, mid), Pos2::new(cx - 2.0, mid + 4.0)]
                    };
                    p.add(egui::Shape::line(pts.to_vec(), Stroke::new(1.3_f32, arrow)));
                    box_rect = Some(b.expand(4.0));
                }
                let _ = (ri, &row.carry, row.last);
                let icon_rect = Rect::from_min_size(Pos2::new(icon_x, rect.center().y - 8.0), Vec2::splat(16.0));
                match self.shell_icons.get(&row.key) {
                    Some(tex) => {
                        p.image(tex.id(), icon_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    }
                    None => file_icon(p, icon_rect.shrink2(Vec2::new(0.0, 1.5)), true, None, "", true),
                }
                let fg = if selected && focused { highlight_text() } else { INK };
                let galley = p.layout_no_wrap(row.name.clone(), font.clone(), fg);
                let text_rect = Rect::from_min_size(Pos2::new(icon_x + 19.0, rect.center().y - galley.size().y / 2.0 - 1.0), galley.size() + Vec2::new(4.0, 2.0));
                p.galley(Pos2::new(text_rect.left() + 2.0, text_rect.top() + 1.0), galley, fg);
                if selected && focused {
                    focus_rect(p, full);
                }
                let on_box = resp.interact_pointer_pos().is_some_and(|pos| box_rect.is_some_and(|b| b.contains(pos)));
                if resp.double_clicked() || (resp.clicked() && on_box) {
                    toggle = Some(row.key.clone());
                } else if resp.clicked() {
                    select = Some(ri);
                }
            }
        });
        let resp = ui.allocate_rect(r, Sense::hover());
        if resp.hovered() && ui.input(|i| i.pointer.any_pressed()) {
            self.tree_focus = true;
        }
        if let Some(k) = toggle {
            self.tree_focus = true;
            self.tree_toggle(&k);
        } else if let Some(i) = select {
            self.tree_focus = true;
            self.tree_select(&rows[i]);
        }
    }

    pub(super) fn shortcuts_list(&mut self, ui: &mut egui::Ui) {
        let mut places: Vec<PathBuf> = Vec::new();
        if let Some(h) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            places.push(h.join("Desktop"));
            places.push(h.join("Documents"));
            places.push(h.join("Downloads"));
        }
        places.push(files::pictures_folder());
        places.extend(files::roots());
        let r = ui.available_rect_before_wrap();
        ui.painter().rect_filled(r, 0.0, WELL);
        bevel(ui.painter(), r, true);
        let inner = r.shrink(2.0);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(Align::Min)));
        child.set_clip_rect(inner);
        let mut go = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("shortcuts").show(&mut child, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for path in places.into_iter().filter(|p| p.is_dir()) {
                let label = if path.parent().is_none() { files::drive_label(&path) } else { files::display_name(&path) };
                let key = format!("file:{}", path.display());
                if !self.shell_icons.contains_key(&key) {
                    if let Some(icon) = shellns::path_icon(&path) {
                        let tex = ui.ctx().load_texture(key.clone(), to_color_image(&icon), egui::TextureOptions::LINEAR);
                        self.shell_icons.insert(key.clone(), tex);
                    }
                }
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), TREE_ROW), Sense::click());
                let here = norm(&self.folder) == norm(&path);
                let icon_rect = Rect::from_min_size(Pos2::new(rect.left() + 3.0, rect.center().y - 8.0), Vec2::splat(16.0));
                match self.shell_icons.get(&key) {
                    Some(tex) => {
                        ui.painter().image(tex.id(), icon_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    }
                    None => file_icon(ui.painter(), icon_rect, true, None, "", true),
                }
                let galley = ui.painter().layout_no_wrap(label, FontId::proportional(NAME_FONT), if here { highlight_text() } else { INK });
                let tr = Rect::from_min_size(Pos2::new(rect.left() + 22.0, rect.center().y - galley.size().y / 2.0 - 1.0), galley.size() + Vec2::new(4.0, 2.0));
                if here {
                    ui.painter().rect_filled(tr, 0.0, highlight());
                }
                ui.painter().galley(Pos2::new(tr.left() + 2.0, tr.top() + 1.0), galley, INK);
                if resp.clicked() && !here {
                    go = Some(path);
                }
            }
        });
        ui.allocate_rect(r, Sense::hover());
        if let Some(p) = go {
            self.open_folder(p);
        }
    }
}
