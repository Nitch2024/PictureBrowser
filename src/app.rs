
mod actions;
mod batch;
mod browser;
mod dialogs;
mod edit;
mod options;
mod pdf;
mod pdf_text;
mod skin;
mod tree;
mod viewer;

use crate::decode::{self, Format};
use crate::files::{self, Entry, SortBy};
use crate::loader::{Done, Loader, ThumbKind};
use crate::settings::{PreviewPos, Settings};
use egui::{Color32, CornerRadius, Pos2, Rect, Stroke, TextureHandle, Vec2};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::settings_store::{SettingsStore, PREFERENCES as SETTINGS_KEY};

const FACE: Color32 = Color32::from_rgb(240, 240, 240);
const WELL: Color32 = Color32::WHITE;
const SHADOW: Color32 = Color32::from_rgb(208, 208, 208);
const DARK: Color32 = Color32::from_rgb(160, 160, 160);
const MUTED: Color32 = Color32::from_rgb(109, 109, 109);
const TITLE: Color32 = Color32::WHITE;
const ACCENT: Color32 = Color32::from_rgb(0, 95, 184);
const INK: Color32 = Color32::BLACK;
const LIST_BG: Color32 = Color32::WHITE;
const LIST_INK: Color32 = Color32::BLACK;
const THUMB_AREA: Color32 = Color32::WHITE;
const HOVER: Color32 = Color32::from_rgb(229, 243, 255);
const SEL_EDGE: Color32 = Color32::from_rgb(153, 209, 255);

fn highlight() -> Color32 {
    static C: std::sync::OnceLock<Color32> = std::sync::OnceLock::new();
    *C.get_or_init(|| sys_color(13).unwrap_or(Color32::from_rgb(0, 120, 215)))
}

fn highlight_text() -> Color32 {
    static C: std::sync::OnceLock<Color32> = std::sync::OnceLock::new();
    *C.get_or_init(|| sys_color(14).unwrap_or(Color32::WHITE))
}

#[cfg(windows)]
fn sys_color(index: i32) -> Option<Color32> {
    let c = unsafe { windows::Win32::Graphics::Gdi::GetSysColor(windows::Win32::Graphics::Gdi::SYS_COLOR_INDEX(index)) };
    Some(Color32::from_rgb((c & 0xff) as u8, ((c >> 8) & 0xff) as u8, ((c >> 16) & 0xff) as u8))
}

#[cfg(not(windows))]
fn sys_color(_index: i32) -> Option<Color32> {
    None
}

fn vgrad(p: &egui::Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.left_top(), top);
    m.colored_vertex(r.right_top(), top);
    m.colored_vertex(r.right_bottom(), bottom);
    m.colored_vertex(r.left_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(m));
}

fn bar_background(ui: &egui::Ui) {
    let r = ui.max_rect().expand(4.0);
    ui.painter().rect_filled(r, 0.0, FACE);
    ui.painter().line_segment([r.left_bottom() - Vec2::new(0.0, 0.5), r.right_bottom() - Vec2::new(0.0, 0.5)], Stroke::new(1.0_f32, Color32::from_gray(225)));
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Mode {
    Browser,
    Viewer,
    Pdf,
}

enum Slot {
    Pending,
    Ready(TextureHandle),
    Failed,
}

struct ViewImage {
    frames: Vec<(TextureHandle, u32)>,
    size: Vec2,
    props: String,
    format: Format,
    decoder: &'static str,
    secs: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Zoom {
    Auto,
    Fit,
    Scale(f32),
}

struct InlineRename {
    path: PathBuf,
    text: String,
    started: bool,
    drawn: bool,
    finish: Option<bool>,
}

enum Dialog {
    None,
    Rename { path: PathBuf, text: String },
    Delete { paths: Vec<PathBuf> },
    Options(options::OptionsState),
    #[cfg(windows)]
    FileDefaults(std::sync::mpsc::Receiver<Vec<String>>),
    Batch(Box<batch::BatchState>),
    BatchRun(Box<batch::RunState>),
    Resize { spec: crate::imgedit::ResizeSpec, size: (u32, u32) },
    AdjustImage { adjust: crate::imgedit::Adjust, base: Box<image::RgbaImage>, shown: Option<crate::imgedit::Adjust> },
    SaveEdit { path: PathBuf, how: edit::Leave },
    QuickSave { source: PathBuf, format: crate::imgedit::SaveFormat },
    About,
    Help,
    Keys,
    Describe { paths: Vec<PathBuf>, text: String },
    Message(String),
}

pub struct App {
    settings: Settings,
    settings_store: Option<SettingsStore>,
    mode: Mode,
    pdf: Option<pdf::PdfView>,
    folder: PathBuf,
    path_text: String,
    entries: Vec<Entry>,
    index_of: HashMap<PathBuf, usize>,
    selected: BTreeSet<usize>,
    focus: Option<usize>,
    anchor: Option<usize>,
    scroll_to_focus: bool,
    grid_columns: usize,
    list_rows: usize,
    history: Vec<PathBuf>,
    tree_reveal: Option<PathBuf>,
    tree_open: HashSet<String>,
    shell_kids: HashMap<String, Vec<crate::shellns::ShellItem>>,
    shell_icons: HashMap<String, TextureHandle>,
    tree_sel: Option<String>,
    tree_focus: bool,
    tree_scroll: bool,
    pending_tab: Option<bool>,
    loader: Loader,
    thumbs: HashMap<PathBuf, Slot>,
    previews: HashMap<PathBuf, Slot>,
    images: Vec<PathBuf>,
    navigate_folder: bool,
    current: usize,
    ticket: u64,
    cache: HashMap<PathBuf, ViewImage>,
    loading: HashSet<PathBuf>,
    errors: HashMap<PathBuf, String>,
    zoom: Zoom,
    zoom_lock: bool,
    pan: Vec2,
    frame: usize,
    frame_since: Instant,
    fullscreen: bool,
    on_top: bool,
    on_top_applied: bool,
    dialog: Dialog,
    screenshot: Option<PathBuf>,
    frames_drawn: u32,
    shot_requested: bool,
    paste_seen: bool,
    renaming: Option<InlineRename>,
    columns_fitted: u64,
    handed: Option<std::sync::mpsc::Receiver<PathBuf>>,
    startup_mode: std::sync::Arc<std::sync::atomic::AtomicU8>,
    startup_cloaked: bool,
    restore_maximized: bool,
    icon_set: bool,
    edit: Option<edit::Edit>,
    crop_mode: bool,
    crop_sel: Option<Rect>,
    crop_from: Option<Pos2>,
    adjust_preview: Option<TextureHandle>,
    hwnd: Option<isize>,
    drag_out: Option<usize>,
    release_after_drag: bool,
    tip_item: Option<usize>,
    tip_since: Option<f64>,
    tip_shown: bool,
    tip_for: Option<usize>,
    taken: std::cell::RefCell<HashMap<PathBuf, Option<String>>>,
    test_keys: std::collections::VecDeque<TestInput>,
    hook_frames: u32,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, start: Option<PathBuf>, screenshot: Option<PathBuf>, restore_maximized: bool, settings_store: Option<SettingsStore>) -> App {
        let mut settings: Settings = cc.storage.and_then(|s| eframe::get_value(s, SETTINGS_KEY)).unwrap_or_default();
        if settings.startup_files == 1 {
            settings.startup_files = 0;
        }
        if !settings.xn_template {
            settings.thumb_w = 128;
            settings.thumb_h = 96;
            settings.thumb_border = 3;
            settings.xn_template = true;
        }
        if screenshot.is_some() {
            if let Ok(v) = std::env::var("PICTURE_BROWSER_SET") {
                for (k, val) in v.split(',').filter_map(|kv| kv.split_once('=')) {
                    let on = val.trim() == "1";
                    match k.trim() {
                        "system_icons" => settings.system_icons = on,
                        "column_autowidth" => settings.column_autowidth = on,
                        "gridlines" => settings.gridlines = on,
                        "pdf_show_gaps" => settings.pdf_show_gaps = on,
                        "pdf_load_neighbors" => settings.pdf_load_neighbors = on,
                        "comic_load_neighbors" => settings.comic_load_neighbors = on,
                        "pdf_filter_out" => settings.pdf_filter_out = on,
                        "comic_filter_out" => settings.comic_filter_out = on,
                        "full_row_select" => settings.full_row_select = on,
                        _ => {}
                    }
                }
            }
        }
        Self::apply_style(&cc.egui_ctx);
        let loader = Loader::new(&cc.egui_ctx);
        let mut app = App {
            settings,
            settings_store,
            mode: Mode::Browser,
            pdf: None,
            folder: PathBuf::new(),
            path_text: String::new(),
            entries: Vec::new(),
            index_of: HashMap::new(),
            selected: BTreeSet::new(),
            focus: None,
            anchor: None,
            scroll_to_focus: false,
            grid_columns: 1,
            list_rows: 1,
            history: Vec::new(),
            tree_reveal: None,
            tree_open: [crate::shellns::THIS_PC.to_string()].into_iter().collect(),
            shell_kids: HashMap::new(),
            shell_icons: HashMap::new(),
            tree_sel: None,
            tree_focus: false,
            tree_scroll: false,
            pending_tab: None,
            paste_seen: false,
            renaming: None,
            columns_fitted: 0,
            handed: None,
            startup_mode: Default::default(),
            startup_cloaked: false,
            restore_maximized,
            icon_set: false,
            edit: None,
            crop_mode: false,
            crop_sel: None,
            crop_from: None,
            adjust_preview: None,
            hwnd: None,
            drag_out: None,
            release_after_drag: false,
            tip_item: None,
            tip_since: None,
            tip_shown: false,
            tip_for: None,
            taken: Default::default(),
            test_keys: if screenshot.is_some() { std::env::var("PICTURE_BROWSER_KEYS").map(|v| parse_test_keys(&v)).unwrap_or_default() } else { Default::default() },
            hook_frames: 0,
            loader,
            thumbs: HashMap::new(),
            previews: HashMap::new(),
            images: Vec::new(),
            navigate_folder: false,
            current: 0,
            ticket: 0,
            cache: HashMap::new(),
            loading: HashSet::new(),
            errors: HashMap::new(),
            zoom: Zoom::Auto,
            zoom_lock: false,
            pan: Vec2::ZERO,
            frame: 0,
            frame_since: Instant::now(),
            fullscreen: false,
            on_top: false,
            on_top_applied: false,
            dialog: Dialog::None,
            screenshot,
            frames_drawn: 0,
            shot_requested: false,
        };
        let start_file = start.as_ref().filter(|p| p.is_file()).cloned();
        let folder = match &start {
            Some(p) if p.is_dir() => p.clone(),
            Some(p) if p.is_file() => p.parent().map(Path::to_path_buf).unwrap_or_else(files::pictures_folder),
            _ => app.settings.last_folder.clone().filter(|p| app.settings.remember_dir && p.is_dir()).unwrap_or_else(files::pictures_folder),
        };
        app.open_folder(folder);
        if let Some(f) = start_file {
            let f = std::fs::canonicalize(&f).map(strip_verbatim).unwrap_or(f);
            if let Some(&i) = app.index_of.get(&f) {
                app.set_focus(i, false, false);
            }
            app.open_viewer_at(&f);
        }
        app.startup_mode.store(app.settings.startup_files, std::sync::atomic::Ordering::Relaxed);
        if app.screenshot.is_none() {
            app.handed = crate::instance::listen(cc.egui_ctx.clone(), app.startup_mode.clone());
        }
        if let Ok(v) = std::env::var("PICTURE_BROWSER_OPEN") {
            let (what, category) = v.split_once(':').map(|(a, b)| (a.to_string(), b.parse().unwrap_or(0))).unwrap_or((v.clone(), 0));
            match what.as_str() {
                "options" => {
                    app.open_options();
                    if let Dialog::Options(s) = &mut app.dialog {
                        s.category = category;
                    }
                }
                "keys" => app.dialog = Dialog::Keys,
                "help" => app.dialog = Dialog::Help,
                "about" => app.dialog = Dialog::About,
                "thumbs" => app.settings.view = crate::settings::ViewMode::Thumbnails,
                "details" => app.settings.view = crate::settings::ViewMode::Details,
                _ => {}
            }
        }
        if let Some(store) = &mut app.settings_store {
            store.remember_preferences(&app.settings);
        }
        app
    }


    fn open_folder(&mut self, folder: PathBuf) {
        let folder = std::fs::canonicalize(&folder).map(strip_verbatim).unwrap_or(folder);
        if self.folder != folder && !self.folder.as_os_str().is_empty() {
            self.history.push(self.folder.clone());
        }
        self.folder = folder.clone();
        self.path_text = folder.to_string_lossy().to_string();
        self.settings.last_folder = Some(folder.clone());
        self.tree_reveal = Some(folder);
        self.reload_listing(None);
    }

    fn reload_listing(&mut self, keep_focus: Option<PathBuf>) {
        self.loader.new_generation();
        self.thumbs.clear();
        self.previews.clear();
        let mut entries = files::list(&self.folder, self.settings.show_hidden, self.settings.images_only).unwrap_or_default();
        for entry in &mut entries {
            if let Some(&index) = self.index_of.get(&entry.path) {
                let previous = &self.entries[index];
                if entry.size == previous.size && entry.modified == previous.modified {
                    entry.props.clone_from(&previous.props);
                }
            }
        }
        self.entries = entries;
        self.selected.clear();
        self.focus = None;
        self.anchor = None;
        self.resort();
        let target = keep_focus.and_then(|p| self.index_of.get(&p).copied()).or_else(|| self.entries.iter().position(|e| e.format.is_some()));
        if let Some(i) = target {
            self.set_focus(i, false, false);
        }
        self.request_image_info();
    }

    fn request_image_info(&self) {
        self.loader.request_info(self.entries.iter()
            .filter(|entry| entry.format.is_some() && entry.props.is_empty())
            .map(|entry| entry.path.clone())
            .collect());
    }

    fn resort(&mut self) {
        let focused = self.focus.map(|i| self.entries[i].path.clone());
        let anchor = self.anchor.and_then(|i| self.entries.get(i)).map(|entry| entry.path.clone());
        let chosen: Vec<PathBuf> = self.selected.iter().map(|&i| self.entries[i].path.clone()).collect();
        files::sort(&mut self.entries, self.settings.sort_by, self.settings.sort_reverse);
        self.index_of = self.entries.iter().enumerate().map(|(i, e)| (e.path.clone(), i)).collect();
        self.selected = chosen.iter().filter_map(|p| self.index_of.get(p).copied()).collect();
        self.focus = focused.and_then(|p| self.index_of.get(&p).copied());
        self.anchor = anchor.and_then(|p| self.index_of.get(&p).copied());
    }

    fn focused_path(&self) -> Option<PathBuf> {
        self.focus.map(|i| self.entries[i].path.clone())
    }

    fn set_focus(&mut self, i: usize, ctrl: bool, shift: bool) {
        if i >= self.entries.len() {
            return;
        }
        if shift {
            let a = self.anchor.unwrap_or(i);
            if !ctrl {
                self.selected.clear();
            }
            for k in a.min(i)..=a.max(i) {
                self.selected.insert(k);
            }
        } else if ctrl {
            if !self.selected.remove(&i) {
                self.selected.insert(i);
            }
            self.anchor = Some(i);
        } else {
            self.selected.clear();
            self.selected.insert(i);
            self.anchor = Some(i);
        }
        self.focus = Some(i);
        self.scroll_to_focus = true;
    }

    fn activate(&mut self, i: usize) {
        let e = self.entries[i].clone();
        if e.is_dir {
            self.open_folder(e.path);
        } else if e.format.is_some() || decode::is_paged_document(&e.path) {
            self.open_viewer_at(&e.path);
        } else {
            open_with_shell(&e.path);
        }
    }

    fn go_up(&mut self) {
        let here = self.folder.clone();
        if let Some(parent) = here.parent() {
            self.open_folder(parent.to_path_buf());
            if let Some(&i) = self.index_of.get(&here) {
                self.set_focus(i, false, false);
            }
        }
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = self.selected.iter().map(|&i| self.entries[i].path.clone()).collect();
        if v.is_empty() {
            if let Some(i) = self.focus {
                v.push(self.entries[i].path.clone());
            }
        }
        v
    }

    fn selected_images(&self) -> Vec<PathBuf> {
        self.selected_paths().into_iter().filter(|p| decode::is_image(p)).collect()
    }


    fn take_handed_image(&mut self, ctx: &egui::Context, path: PathBuf) {
        let path = strip_verbatim(path);
        if !path.is_file() {
            return;
        }
        self.renaming = None;
        if let Some(dir) = path.parent() {
            self.open_folder(dir.to_path_buf());
        }
        if let Some(&i) = self.index_of.get(&path) {
            self.set_focus(i, false, false);
        }
        self.open_viewer_at(&path);
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn open_viewer_at(&mut self, path: &Path) {
        if decode::is_paged_document(path) {
            if !self.leaving_edit(edit::Leave::Browser) {
                self.enter_viewer();
                self.show_document(path, false);
            }
            return;
        }
        self.pdf = None;
        let sel = self.selected_images();
        let use_selection = sel.len() > 1 && sel.iter().any(|p| p == path);
        self.navigate_folder = !use_selection && self.settings.view_all_in_folder;
        self.images = if use_selection {
            sel
        } else if self.navigate_folder {
            self.entries.iter().filter(|e| e.format.is_some()).map(|e| e.path.clone()).collect()
        } else {
            vec![path.to_path_buf()]
        };
        if self.images.is_empty() {
            self.images.push(path.to_path_buf());
        }
        self.current = self.images.iter().position(|p| p == path).unwrap_or(0);
        self.enter_viewer();
        self.show_current();
    }

    fn show_current(&mut self) {
        self.leaving_edit(edit::Leave::Moved);
        self.frame = 0;
        self.frame_since = Instant::now();
        self.pan = Vec2::ZERO;
        if !self.zoom_lock && self.settings.reset_zoom {
            self.zoom = Zoom::Auto;
        }
        let Some(path) = self.images.get(self.current).cloned() else { return };
        self.ensure_loaded(&path);
        let n = self.images.len();
        let keep: Vec<PathBuf> = [self.current + n - 1, self.current, self.current + 1].iter().map(|&k| self.images[k % n].clone()).collect();
        self.cache.retain(|p, _| keep.contains(p));
        if n > 1 {
            let next = self.images[(self.current + 1) % n].clone();
            self.ensure_loaded(&next);
        }
    }

    fn ensure_loaded(&mut self, path: &Path) {
        if self.cache.contains_key(path) || self.loading.contains(path) || self.errors.contains_key(path) {
            return;
        }
        self.ticket += 1;
        self.loading.insert(path.to_path_buf());
        self.loader.request_full(path.to_path_buf(), self.ticket);
    }

    fn reload_current(&mut self) {
        if let Some(p) = self.images.get(self.current).cloned() {
            if self.edit.as_ref().is_some_and(|e| e.path == p) {
                self.edit = None;
            }
            self.cache.remove(&p);
            self.errors.remove(&p);
            self.show_current();
        }
    }

    fn step(&mut self, delta: isize) {
        let n = self.images.len() as isize;
        if n == 0 {
            return;
        }
        let forward = delta > 0;
        if self.navigate_folder && self.settings.view_all_in_folder {
            if let Some(path) = self.adjacent_viewable(&self.images[self.current], forward, true) {
                if decode::is_paged_document(&path) {
                    let start_at_end = !forward;
                    if !self.leaving_edit(edit::Leave::Document { path: path.clone(), start_at_end }) {
                        self.show_document(&path, start_at_end);
                    }
                    return;
                }
                if let Some(index) = self.images.iter().position(|image| image == &path) {
                    self.current = index;
                    self.show_current();
                    return;
                }
            }
        }
        self.current = (self.current as isize + delta).rem_euclid(n) as usize;
        self.show_current();
    }

    fn enter_viewer(&mut self) {
        self.mode = Mode::Viewer;
        self.fullscreen = self.settings.start_full_screen;
        self.on_top = self.settings.always_on_top;
    }

    fn back_to_browser(&mut self) {
        if self.leaving_edit(edit::Leave::Browser) {
            return;
        }
        let pdf_path = self.pdf.take().map(|pdf| pdf.path);
        self.mode = Mode::Browser;
        self.fullscreen = false;
        self.on_top = false;
        if let Some(p) = pdf_path.or_else(|| self.images.get(self.current).cloned()) {
            if let Some(&i) = self.index_of.get(&p) {
                self.set_focus(i, false, false);
            }
        }
    }

    fn current_image(&self) -> Option<&ViewImage> {
        self.images.get(self.current).and_then(|p| self.cache.get(p))
    }

    fn effective_scale(&self, avail: Vec2) -> f32 {
        let Some(img) = self.current_image() else { return 1.0 };
        let fit = (avail.x / img.size.x).min(avail.y / img.size.y).max(0.0001);
        match self.zoom {
            Zoom::Scale(s) => s,
            Zoom::Fit => fit,
            Zoom::Auto => {
                if (fit < 1.0 && self.settings.auto_shrink) || (fit > 1.0 && self.settings.auto_zoom) {
                    fit
                } else {
                    1.0
                }
            }
        }
    }

    fn zoom_step(&mut self, more: bool, avail: Vec2) {
        const LEVELS: [f32; 17] = [1.0 / 16.0, 1.0 / 12.0, 1.0 / 8.0, 1.0 / 6.0, 1.0 / 4.0, 1.0 / 3.0, 1.0 / 2.0, 2.0 / 3.0, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0];
        let s = self.effective_scale(avail);
        let next = if more {
            LEVELS.iter().copied().find(|&l| l > s * 1.001).unwrap_or(16.0)
        } else {
            LEVELS.iter().rev().copied().find(|&l| l < s * 0.999).unwrap_or(1.0 / 16.0)
        };
        self.zoom = Zoom::Scale(next);
    }


    fn pump(&mut self, ctx: &egui::Context) {
        let max_side = ctx.input(|i| i.max_texture_side) as u32;
        let mut properties_changed = false;
        while let Ok(done) = self.loader.results.try_recv() {
            match done {
                Done::Thumb { path, kind, generation, result } => {
                    if generation != self.loader.generation.load(std::sync::atomic::Ordering::Relaxed) {
                        continue;
                    }
                    let slot = match result {
                        Ok((img, props)) => {
                            properties_changed |= self.cache_image_info(&path, props);
                            Slot::Ready(ctx.load_texture(format!("{kind:?}:{}", path.display()), to_color_image(&img), egui::TextureOptions::LINEAR))
                        }
                        Err(_) => Slot::Failed,
                    };
                    match kind {
                        ThumbKind::Thumb => self.thumbs.insert(path, slot),
                        ThumbKind::Preview => self.previews.insert(path, slot),
                    };
                }
                Done::Info { path, generation, props } => {
                    if generation == self.loader.generation.load(std::sync::atomic::Ordering::Relaxed) {
                        properties_changed |= self.cache_image_info(&path, props);
                    }
                }
                Done::Full { path, result, secs, .. } => {
                    self.loading.remove(&path);
                    match result {
                        Ok(d) => {
                            let props = d.properties();
                            let (w, h) = d.size();
                            let frames = d
                                .frames
                                .into_iter()
                                .enumerate()
                                .map(|(k, (img, delay))| {
                                    let img = if img.width() > max_side || img.height() > max_side {
                                        let s = max_side as f32 / img.width().max(img.height()) as f32;
                                        image::imageops::resize(&img, ((img.width() as f32 * s) as u32).max(1), ((img.height() as f32 * s) as u32).max(1), image::imageops::FilterType::Triangle)
                                    } else {
                                        img
                                    };
                                    (ctx.load_texture(format!("full{k}:{}", path.display()), to_color_image(&img), egui::TextureOptions::LINEAR), delay)
                                })
                                .collect();
                            self.cache.insert(path, ViewImage { frames, size: Vec2::new(w as f32, h as f32), props, format: d.format, decoder: d.decoder, secs });
                        }
                        Err(e) => {
                            self.errors.insert(path, e);
                        }
                    }
                }
            }
        }
        if properties_changed && self.settings.sort_by == files::SortBy::ImageProperties {
            self.resort();
        }
    }

    fn cache_image_info(&mut self, path: &Path, props: String) -> bool {
        let Some(&index) = self.index_of.get(path) else { return false };
        let entry = &mut self.entries[index];
        if !entry.props.is_empty() {
            return false;
        }
        entry.props = props;
        true
    }

    fn apply_style(ctx: &egui::Context) {
        install_system_font(ctx);
        LABEL_FONTS_READY.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut style = (*ctx.style()).clone();
        let mut v = egui::Visuals::light();
        v.panel_fill = FACE;
        v.window_fill = Color32::from_rgb(249, 249, 249);
        v.extreme_bg_color = WELL;
        v.faint_bg_color = FACE;
        v.code_bg_color = WELL;
        v.override_text_color = None;
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = highlight();
        v.selection.stroke = Stroke::new(1.0_f32, INK);
        v.text_cursor.stroke = Stroke::new(1.5_f32, INK);
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(8);
        v.window_shadow = egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(45) };
        v.popup_shadow = egui::Shadow { offset: [0, 3], blur: 12, spread: 0, color: Color32::from_black_alpha(40) };
        v.window_stroke = Stroke::new(1.0_f32, Color32::from_gray(215));
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        v.striped = false;
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(4);
            w.fg_stroke = Stroke::new(1.0_f32, INK);
            w.expansion = 0.0;
            w.bg_stroke = Stroke::new(1.0_f32, SHADOW);
        }
        v.widgets.noninteractive.bg_fill = FACE;
        v.widgets.noninteractive.weak_bg_fill = FACE;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_gray(220));
        v.widgets.inactive.bg_fill = Color32::from_gray(253);
        v.widgets.inactive.weak_bg_fill = Color32::from_gray(253);
        v.widgets.hovered.bg_fill = Color32::from_gray(246);
        v.widgets.hovered.weak_bg_fill = Color32::from_gray(246);
        v.widgets.active.bg_fill = Color32::from_gray(240);
        v.widgets.active.weak_bg_fill = Color32::from_gray(240);
        v.widgets.open.bg_fill = Color32::from_gray(246);
        v.widgets.open.weak_bg_fill = Color32::from_gray(229);
        v.widgets.open.bg_stroke = Stroke::NONE;
        style.visuals = v;
        style.spacing.item_spacing = Vec2::new(6.0, 3.0);
        style.spacing.button_padding = Vec2::new(8.0, 3.0);
        style.spacing.menu_margin = egui::Margin::same(2);
        style.spacing.window_margin = egui::Margin::same(8);
        style.spacing.interact_size.y = 20.0;
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        style.spacing.scroll.bar_width = 8.0;
        style.spacing.scroll.foreground_color = false;
        style.visuals.widgets.inactive.bg_fill = Color32::from_gray(194);
        style.visuals.widgets.hovered.bg_fill = Color32::from_gray(160);
        style.visuals.widgets.active.bg_fill = Color32::from_gray(130);
        use egui::{FontFamily, FontId, TextStyle};
        style.text_styles = [
            (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(15.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace)),
        ]
        .into();
        ctx.set_style(style);
    }

    fn title(&self, ctx: &egui::Context) {
        let t = match self.mode {
            Mode::Browser if self.settings.title_path => format!("Picture Browser - {}", self.folder.display()),
            Mode::Browser => "Picture Browser".into(),
            Mode::Pdf => self.pdf.as_ref().map_or_else(
                || "Picture Browser".into(),
                |pdf| format!("{} - Picture Browser", files::display_name(&pdf.path)),
            ),
            Mode::Viewer => match self.images.get(self.current) {
                Some(p) => format!("{} - Picture Browser", files::display_name(p)),
                None => "Picture Browser".into(),
            },
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(t));
    }

    fn screenshot_step(&mut self, ctx: &egui::Context) {
        let Some(out) = self.screenshot.clone() else { return };
        self.frames_drawn += 1;
        ctx.request_repaint();
        let busy = self.pdf.as_ref().is_some_and(pdf::PdfView::busy)
            || (self.mode == Mode::Viewer && self.images.get(self.current).is_some_and(|p| self.loading.contains(p)));
        if self.frames_drawn >= 120 && self.test_keys.is_empty() && (!busy || self.frames_drawn >= 900) && !self.shot_requested {
            self.shot_requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            let [w, h] = img.size;
            let mut bytes = Vec::with_capacity(w * h * 4);
            for p in &img.pixels {
                bytes.extend_from_slice(&[p.r(), p.g(), p.b(), 255]);
            }
            if let Some(dir) = out.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                if let Err(e) = buf.save(&out) {
                    eprintln!("could not save screenshot: {e}");
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if std::mem::take(&mut self.release_after_drag) {
            let pos = ctx.input(|i| i.pointer.latest_pos()).unwrap_or(Pos2::ZERO);
            raw_input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
        }
        self.hook_frames += 1;
        if self.hook_frames >= 40 && self.hook_frames % 2 == 0 {
            match self.test_keys.pop_front() {
                Some(TestInput::Key(key, modifiers)) => {
                    raw_input.modifiers = modifiers;
                    for pressed in [true, false] {
                        raw_input.events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
                    }
                }
                Some(TestInput::Text(text)) => raw_input.events.push(egui::Event::Text(text)),
                Some(TestInput::Move(pos)) => raw_input.events.push(egui::Event::PointerMoved(pos)),
                Some(TestInput::Press(pos)) => raw_input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }),
                Some(TestInput::Release(pos)) => raw_input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }),
                Some(TestInput::Wait) | None => {}
            }
        }
        if ctx.memory(|m| m.focused().is_none()) {
            let cmd = egui::Modifiers::COMMAND | egui::Modifiers::CTRL;
            let key = |key: egui::Key, modifiers: egui::Modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
            let mut extra = Vec::new();
            for e in &raw_input.events {
                match e {
                    egui::Event::Cut if raw_input.modifiers.shift && !raw_input.modifiers.command => extra.push(key(egui::Key::Delete, egui::Modifiers::SHIFT)),
                    egui::Event::Cut => extra.push(key(egui::Key::X, cmd)),
                    egui::Event::Copy => extra.push(key(egui::Key::C, cmd)),
                    egui::Event::Paste(_) => {
                        self.paste_seen = true;
                        extra.push(key(egui::Key::V, cmd));
                    }
                    egui::Event::Key { key: egui::Key::V, pressed: false, modifiers, .. } if modifiers.command => {
                        if !std::mem::take(&mut self.paste_seen) {
                            extra.push(key(egui::Key::V, cmd));
                        }
                    }
                    _ => {}
                }
            }
            for e in extra {
                let up = match &e {
                    egui::Event::Key { key, modifiers, .. } => egui::Event::Key { key: *key, physical_key: None, pressed: false, repeat: false, modifiers: *modifiers },
                    _ => continue,
                };
                raw_input.events.push(e);
                raw_input.events.push(up);
            }
        }
        if self.mode != Mode::Browser || !matches!(self.dialog, Dialog::None) || self.renaming.is_some() {
            return;
        }
        raw_input.events.retain(|e| match e {
            egui::Event::Key { key: egui::Key::Tab, pressed, modifiers, .. } => {
                if *pressed {
                    self.pending_tab = Some(modifiers.shift);
                }
                false
            }
            _ => true,
        });
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.screenshot.is_none() {
            eframe::set_value(storage, SETTINGS_KEY, &self.settings);
            if let Some(store) = &mut self.settings_store {
                if let Err(error) = store.save(storage) {
                    eprintln!("Could not save Picture Browser settings: {error}");
                }
            }
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        skin::init(ctx);
        if self.hwnd.is_none() {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(RawWindowHandle::Win32(h)) = frame.window_handle().map(|w| w.as_raw()) {
                let hwnd = h.hwnd.get();
                self.hwnd = Some(hwnd);
                self.startup_cloaked = crate::shellns::cloak_window(hwnd, true);
            }
        }
        if std::mem::take(&mut self.restore_maximized) && !self.fullscreen {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
        if !self.icon_set {
            if let Some(hwnd) = self.hwnd {
                self.icon_set = true;
                crate::shellns::set_window_icons(hwnd, "shell32.dll", 51586);
            }
        }
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("tooltips"), self.settings.tooltips));
        if self.screenshot.is_none() && ctx.input(|i| i.viewport().close_requested()) && self.edit.as_ref().is_some_and(|e| e.modified) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if let Some(e) = &self.edit {
                self.dialog = Dialog::SaveEdit { path: e.path.clone(), how: edit::Leave::Exit };
            }
        }
        self.startup_mode.store(self.settings.startup_files, std::sync::atomic::Ordering::Relaxed);
        let handed: Vec<PathBuf> = self.handed.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for path in handed {
            self.take_handed_image(ctx, path);
        }
        self.pump(ctx);
        match self.mode {
            Mode::Browser => self.browser(ctx),
            Mode::Viewer => self.viewer(ctx),
            Mode::Pdf => self.pdf_view(ctx),
        }
        self.dialogs(ctx);
        if self.on_top != self.on_top_applied && self.screenshot.is_none() {
            self.on_top_applied = self.on_top;
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if self.on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }));
        }
        self.title(ctx);
        if self.startup_cloaked {
            if ctx.cumulative_pass_nr() < 2 {
                ctx.request_repaint();
            } else if let Some(hwnd) = self.hwnd {
                crate::shellns::cloak_window(hwnd, false);
                self.startup_cloaked = false;
                if self.screenshot.is_none() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            }
        }
        self.screenshot_step(ctx);
    }
}


fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if !rest.starts_with("UNC") {
            return PathBuf::from(rest);
        }
    }
    p
}

fn to_color_image(img: &image::RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

fn open_with_shell(path: &Path) {
    let _ = crate::shell::verb(path.as_os_str(), "open");
}

fn bevel(painter: &egui::Painter, r: Rect, _sunken: bool) {
    painter.rect_stroke(r, 0.0, Stroke::new(1.0_f32, Color32::from_gray(214)), egui::StrokeKind::Inside);
}

fn tint32(f: Format) -> Color32 {
    let (r, g, b) = match f {
        Format::Jpeg => (237, 237, 202),
        Format::Gif => (220, 235, 220),
        Format::Png => (232, 222, 220),
        Format::Bmp => (227, 227, 255),
        Format::Tiff => (192, 197, 235),
        Format::Tga => (230, 255, 255),
        Format::Pcx => (235, 230, 230),
        Format::Psd => (255, 255, 227),
        Format::Ico => (217, 247, 227),
        Format::Pnm => (235, 225, 159),
        Format::Webp => (225, 240, 230),
        Format::Avif => (240, 225, 240),
        Format::Jxl => (225, 235, 245),
        Format::Heic => (245, 235, 220),
        Format::Svg => (255, 238, 222),
        Format::Dds | Format::Hdr | Format::Qoi => (216, 216, 216),
    };
    Color32::from_rgb(r, g, b)
}

fn row_tint(f: Format, mode: u8) -> Option<Color32> {
    match mode {
        0 => None,
        1 => Some(Color32::from_rgb(237, 237, 202)),
        _ => Some(tint32(f)),
    }
}

fn install_system_font(ctx: &egui::Context) {
    let dir = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows")).join("Fonts");
    let Some(bytes) = ["segoeui.ttf", "tahoma.ttf"].iter().find_map(|f| std::fs::read(dir.join(f)).ok()) else { return };
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("ui".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
    fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "ui".into());
    if let Ok(sym) = std::fs::read(dir.join("seguisym.ttf")) {
        fonts.font_data.insert("symbols".into(), std::sync::Arc::new(egui::FontData::from_owned(sym)));
        fonts.families.entry(egui::FontFamily::Proportional).or_default().push("symbols".into());
    }
    let fallback = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    let mut installed = Vec::new();
    for (name, file) in LABEL_FONTS {
        if let Ok(bytes) = std::fs::read(dir.join(file)) {
            let key = format!("label:{name}");
            fonts.font_data.insert(key.clone(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            let mut chain = vec![key];
            chain.extend(fallback.iter().cloned());
            fonts.families.insert(egui::FontFamily::Name(name.into()), chain);
            installed.push(name.to_string());
        }
    }
    let _ = INSTALLED_LABEL_FONTS.set(installed);
    if let Ok(bytes) = std::fs::read(dir.join("segoeuib.ttf")) {
        fonts.font_data.insert("bold".into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
        let mut chain = vec!["bold".to_string()];
        chain.extend(fallback.iter().cloned());
        fonts.families.insert(egui::FontFamily::Name("Bold".into()), chain);
        BOLD_INSTALLED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    ctx.set_fonts(fonts);
}

static BOLD_INSTALLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn bold_font(size: f32) -> egui::FontId {
    if LABEL_FONTS_READY.load(std::sync::atomic::Ordering::Relaxed) && BOLD_INSTALLED.load(std::sync::atomic::Ordering::Relaxed) {
        egui::FontId::new(size, egui::FontFamily::Name("Bold".into()))
    } else {
        egui::FontId::proportional(size)
    }
}

const LABEL_FONTS: [(&str, &str); 5] = [("Segoe UI", "segoeui.ttf"), ("Tahoma", "tahoma.ttf"), ("Arial", "arial.ttf"), ("Verdana", "verdana.ttf"), ("Calibri", "calibri.ttf")];
static INSTALLED_LABEL_FONTS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

static LABEL_FONTS_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn label_fonts() -> &'static [String] {
    if !LABEL_FONTS_READY.load(std::sync::atomic::Ordering::Relaxed) {
        return &[];
    }
    INSTALLED_LABEL_FONTS.get().map(Vec::as_slice).unwrap_or(&[])
}

fn label_font(name: &str, size: f32) -> egui::FontId {
    if label_fonts().iter().any(|f| f == name) {
        egui::FontId::new(size, egui::FontFamily::Name(name.into()))
    } else {
        egui::FontId::proportional(size)
    }
}

enum TestInput {
    Key(egui::Key, egui::Modifiers),
    Text(String),
    Move(Pos2),
    Press(Pos2),
    Release(Pos2),
    Wait,
}

fn parse_test_keys(s: &str) -> std::collections::VecDeque<TestInput> {
    let point = |v: &str| {
        let (x, y) = v.split_once(',')?;
        Some(Pos2::new(x.trim().parse().ok()?, y.trim().parse().ok()?))
    };
    s.split(';')
        .flat_map(|k| -> Vec<TestInput> {
            let k = k.trim();
            if let Some(text) = k.strip_prefix("Text:") {
                return vec![TestInput::Text(text.to_string())];
            }
            if let Some(v) = k.strip_prefix("Move:") {
                return point(v).map(TestInput::Move).into_iter().collect();
            }
            if k == "Wait" {
                return vec![TestInput::Wait];
            }
            if let Some(v) = k.strip_prefix("Drag:") {
                let n: Vec<f32> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
                let [x1, y1, x2, y2] = n[..] else { return Vec::new() };
                let (a, b) = (Pos2::new(x1, y1), Pos2::new(x2, y2));
                let mut steps = vec![TestInput::Move(a), TestInput::Press(a)];
                steps.extend((1..=4).map(|k| TestInput::Move(a.lerp(b, k as f32 / 4.0))));
                steps.push(TestInput::Release(b));
                return steps;
            }
            if let Some(v) = k.strip_prefix("Click:") {
                return point(v).map(|p| vec![TestInput::Move(p), TestInput::Press(p), TestInput::Release(p)]).unwrap_or_default();
            }
            let mut m = egui::Modifiers::NONE;
            let mut parts: Vec<&str> = k.trim().split('+').collect();
            let Some(name) = parts.pop() else { return Vec::new() };
            for p in parts {
                match p.to_ascii_lowercase().as_str() {
                    "ctrl" => m = m | egui::Modifiers::COMMAND | egui::Modifiers::CTRL,
                    "shift" => m = m | egui::Modifiers::SHIFT,
                    "alt" => m = m | egui::Modifiers::ALT,
                    _ => {}
                }
            }
            let name = match name { "Down" => "ArrowDown", "Up" => "ArrowUp", "Left" => "ArrowLeft", "Right" => "ArrowRight", n => n };
            egui::Key::from_name(name).map(|key| TestInput::Key(key, m)).into_iter().collect()
        })
        .collect()
}

fn file_icon(painter: &egui::Painter, r: Rect, is_dir: bool, format: Option<Format>, name: &str, system_icons: bool) {
    let ext = std::path::Path::new(name).extension().and_then(|e| e.to_str());
    let windows = is_dir || format.is_none() || system_icons;
    if let Some(tex) = windows.then(|| skin::kind_icon(painter.ctx(), is_dir, ext, r.width().min(r.height()))).flatten() {
        let ppp = painter.ctx().pixels_per_point();
        let size = tex.size_vec2() / ppp;
        let min = ((r.center() - size / 2.0) * ppp).round() / ppp;
        painter.image(tex.id(), Rect::from_min_size(min, size), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        return;
    }
    if is_dir {
        painted_folder_icon(painter, r);
        return;
    }
    let page = r.shrink2(Vec2::new(r.width() * 0.12, 0.0));
    let fill = format.map(tint32).unwrap_or(Color32::from_rgb(0xc4, 0xc8, 0xce));
    painter.rect_filled(page, 1.5, fill);
    painter.rect_stroke(page, 1.5, Stroke::new(1.0_f32, Color32::from_rgb(0x55, 0x59, 0x60)), egui::StrokeKind::Inside);
    if format.is_some() {
        let inner = page.shrink(page.width() * 0.18);
        painter.circle_filled(Pos2::new(inner.right() - inner.width() * 0.25, inner.top() + inner.height() * 0.25), inner.width() * 0.13, Color32::from_rgb(0xd0, 0x40, 0x20));
        painter.add(egui::Shape::convex_polygon(
            vec![inner.left_bottom(), Pos2::new(inner.left() + inner.width() * 0.4, inner.top() + inner.height() * 0.45), inner.right_bottom()],
            Color32::from_rgb(0x30, 0x80, 0x40),
            Stroke::NONE,
        ));
    } else {
        for k in 1..4 {
            let y = page.top() + page.height() * (k as f32) / 4.5;
            painter.line_segment([Pos2::new(page.left() + 2.0, y), Pos2::new(page.right() - 2.0, y)], Stroke::new(1.0_f32, MUTED));
        }
    }
}

fn painted_folder_icon(painter: &egui::Painter, r: Rect) {
    let body = Rect::from_min_max(Pos2::new(r.left(), r.top() + r.height() * 0.25), r.right_bottom());
    let tab = Rect::from_min_size(Pos2::new(r.left(), r.top() + r.height() * 0.1), Vec2::new(r.width() * 0.45, r.height() * 0.2));
    painter.rect_filled(tab, 1.0, Color32::from_rgb(255, 200, 74));
    vgrad(painter, body, Color32::from_rgb(255, 255, 170), Color32::from_rgb(255, 200, 74));
    painter.rect_stroke(body, 0.0, Stroke::new(1.0_f32, Color32::from_rgb(197, 140, 0)), egui::StrokeKind::Inside);
}

fn status_bar(ui: &mut egui::Ui, parts: &[String], widths: &[f32]) {
    bar_background(ui);
    let full = ui.available_rect_before_wrap();
    let h = 20.0;
    let row = Rect::from_min_size(full.min, Vec2::new(full.width(), h));
    ui.allocate_rect(row, egui::Sense::hover());
    let mut x = row.left();
    for (k, text) in parts.iter().enumerate() {
        let w = widths.get(k).copied().unwrap_or(row.right() - x);
        let pane = Rect::from_min_size(Pos2::new(x, row.top()), Vec2::new(w.max(10.0) - 3.0, h));
        if k > 0 {
            ui.painter().line_segment([Pos2::new(pane.left() - 2.0, pane.top() + 3.0), Pos2::new(pane.left() - 2.0, pane.bottom() - 3.0)], Stroke::new(1.0_f32, SHADOW));
        }
        ui.painter_at(pane.shrink(2.0)).text(Pos2::new(pane.left() + 4.0, pane.center().y), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(12.0), INK);
        x += w;
    }
}

fn flat_button(ui: &mut egui::Ui, size: Vec2, tip: &str, on: bool, tooltips: bool) -> (egui::Response, Rect) {
    let (rect, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let pressed = resp.is_pointer_button_down_on();
    let r = rect.shrink(1.0);
    if pressed {
        ui.painter().rect_filled(r, 4.0, Color32::from_gray(214));
    } else if on {
        ui.painter().rect_filled(r, 4.0, highlight());
        ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0_f32, SEL_EDGE), egui::StrokeKind::Inside);
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 4.0, Color32::from_gray(229));
    }
    if tooltips {
        resp = resp.on_hover_text(tip);
    }
    (resp, rect)
}

fn tool_icon_name(label: &str) -> Option<&'static str> {
    Some(match label {
        "Up One Level" => "up",
        "View" => "view",
        "Copy to" => "copy_to",
        "Move to" => "move_to",
        "Delete" => "delete",
        "Rename" => "rename",
        "Describe" => "describe",
        "Print" => "print",
        "Refresh" | "Reload" => "reload",
        "Options" => "options",
        "Help" => "help",
        "Browse" => "browse",
        "Previous File" => "previous",
        "Next File" => "next",
        "Previous page in document" => "page_previous",
        "Next page in document" => "page_next",
        "Zoom In" | "Zoom Out" | "Best Fit" | "Actual Size" => "zoom",
        "Full-screen" => "fullscreen",
        "Rotate Left" => "rotate_left",
        "Rotate Right" => "rotate_right",
        _ => return None,
    })
}

fn draw_icon(p: &egui::Painter, ctx: &egui::Context, tex: &TextureHandle, c: Pos2) {
    let ppp = ctx.pixels_per_point();
    let size = Vec2::splat((skin::ICON_POINTS * ppp).round() / ppp);
    let min = ((c - size / 2.0) * ppp).round() / ppp;
    p.image(tex.id(), Rect::from_min_size(min, size), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
}

fn zoom_badge(p: &egui::Painter, label: &str, c: Pos2) {
    let r = 6.5;
    let at = c + Vec2::new(skin::ICON_POINTS / 2.0 - r, skin::ICON_POINTS / 2.0 - r - 1.0);
    p.circle_filled(at + Vec2::new(0.0, 0.8), r + 0.5, Color32::from_black_alpha(40));
    p.circle(at, r, ACCENT, Stroke::new(1.0_f32, Color32::WHITE));
    let w = Stroke::new(1.6_f32, Color32::WHITE);
    match label {
        "Zoom In" => {
            p.line_segment([at - Vec2::new(3.5, 0.0), at + Vec2::new(3.5, 0.0)], w);
            p.line_segment([at - Vec2::new(0.0, 3.5), at + Vec2::new(0.0, 3.5)], w);
        }
        "Zoom Out" => {
            p.line_segment([at - Vec2::new(3.5, 0.0), at + Vec2::new(3.5, 0.0)], w);
        }
        "Best Fit" => {
            let s = Stroke::new(1.2_f32, Color32::WHITE);
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let k = at + Vec2::new(3.3 * dx, 3.3 * dy);
                p.line_segment([k, k - Vec2::new(2.2 * dx, 0.0)], s);
                p.line_segment([k, k - Vec2::new(0.0, 2.2 * dy)], s);
            }
        }
        _ => {
            p.text(at, egui::Align2::CENTER_CENTER, "1:1", egui::FontId::proportional(7.0), Color32::WHITE);
        }
    }
}

fn tool_button(ui: &mut egui::Ui, glyph: &str, label: &str, tip: &str, on: bool) -> bool {
    let tooltips = ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::new("tooltips")).unwrap_or(true));
    let tip = if label.is_empty() { tip.to_string() } else { format!("{label} - {tip}") };
    let (resp, r) = flat_button(ui, Vec2::new(TOOL_SIZE, TOOL_SIZE), &tip, on, tooltips);
    let p = ui.painter();
    let c = r.center();
    if glyph.starts_with("comic_") {
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, ui.is_enabled(), on, label));
        if let Some(tex) = skin::fluent_comic_icon(ui.ctx(), glyph) {
            let bounds = Rect::from_center_size(c, Vec2::splat(skin::ICON_POINTS));
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            p.image(tex.id(), bounds, uv, if on { highlight_text() } else { INK });
            return resp.clicked();
        }
    }
    if let Some(name) = tool_icon_name(label) {
        if let Some(tex) = skin::icon(name) {
            draw_icon(p, ui.ctx(), tex, c);
            if name == "zoom" {
                zoom_badge(p, label, c);
            }
            return resp.clicked();
        }
    }
    let line = |col: Color32| Stroke::new(1.0_f32, col);
    let folder = |at: Pos2| {
        let body = Rect::from_min_size(at + Vec2::new(-7.0, -4.0), Vec2::new(14.0, 10.0));
        p.rect_filled(Rect::from_min_size(body.min + Vec2::new(0.0, -2.0), Vec2::new(6.0, 3.0)), 0.0, Color32::from_rgb(255, 200, 74));
        p.rect_filled(body, 0.0, Color32::from_rgb(255, 255, 170));
        p.rect_stroke(body, 0.0, line(Color32::from_rgb(197, 140, 0)), egui::StrokeKind::Inside);
    };
    match glyph {
        "📁" => folder(c),
        "📂" => {
            folder(c + Vec2::new(2.0, 2.0));
            p.arrow(c + Vec2::new(-8.0, -6.0), Vec2::new(7.0, 6.0), line(ACCENT));
        }
        "📋" => {
            for o in [Vec2::new(-5.0, -6.0), Vec2::new(-1.0, -2.0)] {
                let page = Rect::from_min_size(c + o, Vec2::new(8.0, 10.0));
                p.rect_filled(page, 0.0, Color32::WHITE);
                p.rect_stroke(page, 0.0, line(DARK), egui::StrokeKind::Inside);
            }
        }
        "pdf_single" | "pdf_double" | "pdf_scroll" => {
            let (offsets, size): (&[(f32, f32)], Vec2) = match glyph {
                "pdf_double" => (&[(-6.0, 0.0), (6.0, 0.0)], Vec2::new(10.0, 16.0)),
                "pdf_scroll" => (&[(0.0, -5.5), (0.0, 5.5)], Vec2::new(13.0, 9.0)),
                _ => (&[(0.0, 0.0)], Vec2::new(13.0, 17.0)),
            };
            for &(x, y) in offsets {
                let page = Rect::from_center_size(c + Vec2::new(x, y), size);
                p.rect_filled(page, 1.0, Color32::WHITE);
                p.rect_stroke(page, 1.0, Stroke::new(1.0_f32, ACCENT), egui::StrokeKind::Inside);
            }
        }
        "pdf_search" => {
            let outline = Stroke::new(1.8_f32, ACCENT);
            let center = c - Vec2::splat(2.5);
            p.circle_stroke(center, 5.8, outline);
            p.line_segment([center + Vec2::splat(4.0), c + Vec2::splat(7.0)], outline);
        }
        "flip_v" | "flip_h" => {
            let blue = Color32::from_rgb(0, 103, 192);
            let grey = Stroke::new(1.5_f32, Color32::from_gray(70));
            let (a, b) = if glyph == "flip_v" { (Vec2::new(0.0, -1.0), Vec2::new(1.0, 0.0)) } else { (Vec2::new(-1.0, 0.0), Vec2::new(0.0, 1.0)) };
            for k in -4..4 {
                let t = k as f32 * 2.6;
                p.line_segment([c + b * t, c + b * (t + 1.4)], Stroke::new(1.2_f32, Color32::from_gray(120)));
            }
            let tri = |side: f32| vec![c + a * 2.0 * side + b * -7.0, c + a * 2.0 * side + b * 7.0, c + a * 10.0 * side];
            p.add(egui::Shape::convex_polygon(tri(1.0), blue, Stroke::NONE));
            p.add(egui::Shape::closed_line(tri(-1.0), grey));
        }
        "crop" => {
            let s = Stroke::new(2.0_f32, Color32::from_gray(60));
            let blue = Stroke::new(2.0_f32, Color32::from_rgb(0, 103, 192));
            p.line_segment([c + Vec2::new(-6.0, -10.0), c + Vec2::new(-6.0, 6.0)], s);
            p.line_segment([c + Vec2::new(-6.0, 6.0), c + Vec2::new(10.0, 6.0)], s);
            p.line_segment([c + Vec2::new(-10.0, -6.0), c + Vec2::new(6.0, -6.0)], blue);
            p.line_segment([c + Vec2::new(6.0, -6.0), c + Vec2::new(6.0, 10.0)], blue);
        }
        "resize" => {
            let grey = Stroke::new(1.5_f32, Color32::from_gray(70));
            let blue = Color32::from_rgb(0, 103, 192);
            p.rect_stroke(Rect::from_min_max(c + Vec2::new(-10.0, -10.0), c + Vec2::new(10.0, 10.0)), 2.0, grey, egui::StrokeKind::Inside);
            p.rect_filled(Rect::from_min_max(c + Vec2::new(-10.0, 1.0), c + Vec2::new(-1.0, 10.0)), 1.0, blue);
            p.arrow(c + Vec2::new(0.0, 0.0), Vec2::new(7.0, -7.0), Stroke::new(1.8_f32, blue));
        }
        "adjust" => {
            let blue = Color32::from_rgb(0, 103, 192);
            p.circle_stroke(c, 6.5, Stroke::new(1.6_f32, Color32::from_gray(60)));
            let half: Vec<Pos2> = (0..=16).map(|k| c + Vec2::angled(std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 16.0) * 6.5).collect();
            p.add(egui::Shape::convex_polygon(half, blue, Stroke::NONE));
            for k in 0..8 {
                let d = Vec2::angled(k as f32 * std::f32::consts::FRAC_PI_4);
                p.line_segment([c + d * 9.0, c + d * 11.5], Stroke::new(1.5_f32, Color32::from_gray(60)));
            }
        }
        _ => {
            p.text(c, egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(18.0), Color32::from_gray(60));
        }
    }
    resp.clicked()
}

const TOOL_SIZE: f32 = skin::ICON_POINTS + 9.0;

fn tool_separator(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(11.0, TOOL_SIZE), egui::Sense::hover());
    let x = r.center().x.round() + 0.5;
    ui.painter().line_segment([Pos2::new(x, r.top() + 6.0), Pos2::new(x, r.bottom() - 6.0)], Stroke::new(1.0_f32, SHADOW));
}

fn focus_rect(painter: &egui::Painter, r: Rect) {
    painter.rect_stroke(r, 0.0, Stroke::new(1.0_f32, SEL_EDGE), egui::StrokeKind::Inside);
}

fn classic_menu(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    ui.menu_button(title, |ui| {
        menu_look(ui, true);
        add_contents(ui);
    });
}

fn menu_look(ui: &mut egui::Ui, gutter: bool) {
    let band = Color32::from_gray(229);
    let v = ui.visuals_mut();
    for w in [&mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.weak_bg_fill = band;
        w.bg_fill = band;
        w.bg_stroke = Stroke::NONE;
        w.fg_stroke = Stroke::new(1.0_f32, INK);
        w.corner_radius = CornerRadius::same(4);
    }
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, INK);
    if gutter {
        ui.spacing_mut().button_padding = Vec2::new(24.0, 4.0);
    }
}

fn check_item(ui: &mut egui::Ui, label: &str, key: impl std::fmt::Display, on: bool) -> bool {
    let key = key.to_string();
    let resp = ui.add(egui::Button::new(label).shortcut_text(key));
    if on {
        ui.painter().text(Pos2::new(resp.rect.left() + 12.0, resp.rect.center().y), egui::Align2::CENTER_CENTER, "✓", egui::FontId::proportional(13.0), INK);
    }
    resp.clicked()
}
