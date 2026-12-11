use super::pdf_text::{self, normalize, PageText, TextMatch};
use egui::{Color32, Key, TextureHandle, Vec2};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

const MAX_PAGE_PIXELS: f32 = 2400.0;

pub(super) fn is_pdf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

enum PageEvent {
    Open(Vec<f32>),
    Rendered(usize, Result<egui::ColorImage, String>),
    Failed(String),
}

struct Renderer {
    request: Sender<Vec<usize>>,
    results: Receiver<PageEvent>,
}

impl Renderer {
    fn start(path: PathBuf, ctx: egui::Context) -> Self {
        let (request, pages) = mpsc::channel::<Vec<usize>>();
        let (events, results) = mpsc::channel();
        std::thread::spawn(move || {
            let send = |event| {
                let sent = events.send(event).is_ok();
                ctx.request_repaint();
                sent
            };
            let render_document = || -> Result<(), String> {
                let data = std::fs::read(path).map_err(|err| err.to_string())?;
                let document = Pdf::new(data).map_err(|err| format!("{err:?}"))?;
                let pages_in_document = document.pages();
                if pages_in_document.is_empty() {
                    return Err("The PDF contains no pages.".into());
                }
                let aspects = pages_in_document
                    .iter()
                    .map(|page| {
                        let (w, h) = page.render_dimensions();
                        let aspect = h / w;
                        if aspect.is_finite() && aspect > 0.0 {
                            aspect.clamp(0.025, 40.0)
                        } else {
                            1.0
                        }
                    })
                    .collect();
                if !send(PageEvent::Open(aspects)) {
                    return Ok(());
                }

                let interpreter = InterpreterSettings::default();
                let render_settings = RenderSettings::default();
                let mut pending = VecDeque::new();
                loop {
                    if let Some(latest) = pages.try_iter().last() {
                        pending = latest.into();
                    }
                    let Some(index) = pending.pop_front() else {
                        let Ok(next) = pages.recv() else {
                            return Ok(());
                        };
                        pending = next.into();
                        continue;
                    };
                    if let Some(page) = pages_in_document.get(index) {
                        let (width, height) = page.render_dimensions();
                        let result = if width.is_finite()
                            && height.is_finite()
                            && width >= 1.0
                            && height >= 1.0
                        {
                            let scale = (MAX_PAGE_PIXELS / width.max(height)).min(2.0);
                            if width * scale < 1.0 || height * scale < 1.0 {
                                Err("This PDF page has invalid dimensions.".into())
                            } else {
                                let pixmap = hayro::render(
                                    page,
                                    &RenderCache::new(),
                                    &interpreter,
                                    &render_settings,
                                    &PixmapSettings {
                                        x_scale: scale,
                                        y_scale: scale,
                                        bg_color: WHITE,
                                    },
                                );
                                let size =
                                    [usize::from(pixmap.width()), usize::from(pixmap.height())];
                                Ok(egui::ColorImage::from_rgba_premultiplied(
                                    size,
                                    pixmap.data_as_u8_slice(),
                                ))
                            }
                        } else {
                            Err("This PDF page has invalid dimensions.".into())
                        };
                        if !send(PageEvent::Rendered(index, result)) {
                            return Ok(());
                        }
                    }
                }
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(render_document));
            match result {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    send(PageEvent::Failed(format!(
                        "Could not open the PDF: {error}"
                    )));
                }
                Err(_) => {
                    send(PageEvent::Failed("The PDF could not be rendered.".into()));
                }
            }
        });
        Self { request, results }
    }
}

enum SearchEvent {
    Page(PageText),
    Finished(Result<(), String>),
}

pub(super) struct PdfView {
    pub(super) path: PathBuf,
    renderer: Option<Renderer>,
    page: usize,
    page_count: usize,
    aspects: Vec<f32>,
    pages: HashMap<usize, Result<TextureHandle, String>>,
    wanted: std::ops::Range<usize>,
    columns: usize,
    continuous: bool,
    jump: bool,
    last_gap: f32,
    page_input: String,
    error: Option<String>,
    zoom: f32,
    find: bool,
    focus_find: bool,
    query: String,
    text_pending: Option<Receiver<SearchEvent>>,
    search_started: bool,
    search_error: Option<String>,
    page_text: Vec<PageText>,
    matches: Vec<TextMatch>,
    active_match: Option<usize>,
    pending_next: bool,
    match_jump: Option<egui::Rect>,
}

impl PdfView {
    pub(super) fn new(path: PathBuf, double_page: bool, continuous: bool) -> Self {
        Self {
            path,
            renderer: None,
            page: 0,
            page_count: 0,
            aspects: Vec::new(),
            pages: HashMap::new(),
            wanted: 0..0,
            columns: if double_page { 2 } else { 1 },
            continuous,
            jump: false,
            last_gap: 0.0,
            page_input: String::new(),
            error: None,
            zoom: 1.0,
            find: false,
            focus_find: false,
            query: String::new(),
            text_pending: None,
            search_started: false,
            search_error: None,
            page_text: Vec::new(),
            matches: Vec::new(),
            active_match: None,
            pending_next: false,
            match_jump: None,
        }
    }

    pub(super) fn busy(&self) -> bool {
        (!self.pages.contains_key(&self.page) && self.error.is_none())
            || self.text_pending.is_some()
    }

    fn go(&mut self, page: usize) {
        if page >= self.page_count || page == self.page {
            return;
        }
        self.page = page;
        self.jump = true;
    }

    fn pump(&mut self, ctx: &egui::Context) {
        let renderer = self
            .renderer
            .get_or_insert_with(|| Renderer::start(self.path.clone(), ctx.clone()));
        for event in renderer.results.try_iter() {
            match event {
                PageEvent::Open(aspects) => {
                    self.page_count = aspects.len();
                    self.aspects = aspects;
                }
                PageEvent::Rendered(page, result) if self.wanted.contains(&page) => {
                    self.pages.insert(
                        page,
                        result.map(|image| {
                            ctx.load_texture(
                                format!("pdf:page:{page}"),
                                image,
                                egui::TextureOptions::LINEAR,
                            )
                        }),
                    );
                }
                PageEvent::Failed(error) => self.error = Some(error),
                _ => {}
            }
        }
        if let Some(pending) = &self.text_pending {
            let query = normalize(&self.query);
            loop {
                match pending.try_recv() {
                    Ok(SearchEvent::Page(text)) => {
                        if !query.is_empty() {
                            self.matches
                                .extend(text.matches(self.page_text.len(), &query));
                        }
                        self.page_text.push(text);
                    }
                    Ok(SearchEvent::Finished(result)) => {
                        self.search_error = result.err();
                        self.text_pending = None;
                        break;
                    }
                    Err(TryRecvError::Disconnected) => {
                        self.search_error = Some("The PDF text could not be extracted.".into());
                        self.text_pending = None;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
        }
        if self.pending_next {
            self.next_match(false);
        } else if self.active_match.is_none() && !self.matches.is_empty() {
            self.select_initial_match();
        }
    }

    fn start_search(&mut self, ctx: &egui::Context) {
        if self.search_started {
            return;
        }
        self.search_started = true;
        let path = self.path.clone();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.text_pending = Some(rx);
        std::thread::spawn(move || {
            let send = |event| {
                let sent = tx.send(event).is_ok();
                ctx.request_repaint();
                sent
            };
            let work = || pdf_text::index(&path, |page| send(SearchEvent::Page(page)));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .unwrap_or_else(|_| Err("The PDF text could not be extracted.".into()));
            let _ = tx.send(SearchEvent::Finished(result));
            ctx.request_repaint();
        });
    }

    fn update_matches(&mut self) {
        let query = normalize(&self.query);
        self.matches.clear();
        self.active_match = None;
        self.pending_next = false;
        self.match_jump = None;
        if !query.is_empty() {
            for (page, text) in self.page_text.iter().enumerate() {
                self.matches.extend(text.matches(page, &query));
            }
        }
        self.select_initial_match();
    }

    fn select_initial_match(&mut self) {
        if !self.matches.is_empty() {
            let index = self.matches.partition_point(|hit| hit.page < self.page);
            self.select_match(if index == self.matches.len() {
                0
            } else {
                index
            });
        }
    }

    fn select_match(&mut self, index: usize) {
        let hit = &self.matches[index];
        let page = hit.page;
        if page >= self.page_count {
            return;
        }
        self.match_jump = hit.bounds.first().copied();
        self.active_match = Some(index);
        self.pending_next = false;
        self.go(page);
        self.jump = true;
    }

    fn next_match(&mut self, backwards: bool) {
        let active = self
            .active_match
            .filter(|&index| self.matches[index].page == self.page);
        let index = if backwards {
            self.pending_next = false;
            active
                .unwrap_or_else(|| self.matches.partition_point(|hit| hit.page <= self.page))
                .checked_sub(1)
                .or_else(|| self.matches.len().checked_sub(1))
        } else {
            let next = active.map_or_else(
                || self.matches.partition_point(|hit| hit.page < self.page),
                |index| index + 1,
            );
            if next < self.matches.len() {
                Some(next)
            } else if self.text_pending.is_some() && !self.query.trim().is_empty() {
                self.pending_next = true;
                None
            } else {
                self.pending_next = false;
                (!self.matches.is_empty()).then_some(0)
            }
        };
        if let Some(index) = index {
            self.select_match(index);
        }
    }

    fn toggle_find(&mut self) {
        self.find = !self.find;
        self.focus_find = self.find;
    }

    fn set_columns(&mut self, columns: usize) {
        self.columns = columns;
        self.jump = true;
    }

    fn toggle_continuous(&mut self) {
        self.continuous = !self.continuous;
        self.jump = true;
    }

    fn step(&mut self, forward: bool) {
        let start = self.page / self.columns * self.columns;
        let page = if forward {
            start + self.columns
        } else {
            start.saturating_sub(self.columns)
        };
        self.go(page);
    }

    fn keys(&mut self, ctx: &egui::Context) -> bool {
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, Key::F)) {
            self.find = true;
            self.focus_find = true;
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            if self.find {
                self.find = false;
            } else {
                return true;
            }
        }
        if self.find && ctx.input(|input| input.key_pressed(Key::F3)) {
            self.next_match(ctx.input(|input| input.modifiers.shift));
        }
        if !ctx.wants_keyboard_input() {
            ctx.input(|input| {
                if input.modifiers.alt {
                    if input.key_pressed(Key::Num1) {
                        self.set_columns(1);
                    }
                    if input.key_pressed(Key::Num2) {
                        self.set_columns(2);
                    }
                    if input.key_pressed(Key::C) {
                        self.toggle_continuous();
                    }
                    return;
                }
                if input.key_pressed(Key::PageUp) || input.key_pressed(Key::ArrowLeft) {
                    self.step(false);
                }
                if input.key_pressed(Key::PageDown) || input.key_pressed(Key::ArrowRight) {
                    self.step(true);
                }
                if input.key_pressed(Key::Home) {
                    self.go(0);
                }
                if input.key_pressed(Key::End) {
                    self.go(self.page_count.saturating_sub(1));
                }
                if input.key_pressed(Key::Plus) || input.key_pressed(Key::Equals) {
                    self.zoom_by(1.25);
                }
                if input.key_pressed(Key::Minus) {
                    self.zoom_by(0.8);
                }
            });
        }
        false
    }

    fn search_bar(&mut self, ctx: &egui::Context) {
        if !self.find {
            return;
        }
        self.start_search(ctx);
        egui::TopBottomPanel::top("pdf_search")
            .frame(
                egui::Frame::new()
                    .fill(super::FACE)
                    .inner_margin(egui::Margin::symmetric(4, 3)),
            )
            .show(ctx, |ui| {
                super::bar_background(ui);
                ui.horizontal(|ui| {
                    ui.label("Find");
                    let input = ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .hint_text("Find text")
                            .desired_width(220.0),
                    );
                    if std::mem::take(&mut self.focus_find) {
                        input.request_focus();
                    }
                    if input.changed() {
                        self.update_matches();
                    }
                    let enter = (input.has_focus() || input.lost_focus())
                        && ui.input(|i| i.key_pressed(Key::Enter));
                    let previous = ui
                        .add_enabled(!self.matches.is_empty(), egui::Button::new("Previous"))
                        .clicked();
                    let next = ui
                        .add_enabled(
                            !self.matches.is_empty()
                                || (self.text_pending.is_some() && !self.query.trim().is_empty()),
                            egui::Button::new("Next"),
                        )
                        .clicked();
                    if previous || next || enter {
                        self.next_match(previous || enter && ui.input(|i| i.modifiers.shift));
                        if enter {
                            input.request_focus();
                        }
                    }
                    if let Some(err) = &self.search_error {
                        ui.label(format!("Search unavailable: {err}"));
                    } else if self.text_pending.is_none()
                        && self.page_text.iter().all(PageText::is_empty)
                    {
                        ui.label("No searchable text");
                    } else if self.query.trim().is_empty() && self.text_pending.is_some() {
                        ui.label("Reading text…");
                    } else if !self.query.trim().is_empty() {
                        let status = match (self.matches.len(), self.active_match) {
                            _ if self.pending_next => "Finding next match…".into(),
                            (0, _) if self.text_pending.is_some() => "Searching…".into(),
                            (0, _) => "No matches".into(),
                            (count, current) => {
                                let progress = if self.text_pending.is_some() {
                                    " so far"
                                } else {
                                    ""
                                };
                                current.map_or_else(
                                    || format!("{count} matches{progress}"),
                                    |index| format!("{} of {count} matches{progress}", index + 1),
                                )
                            }
                        };
                        ui.label(status);
                    }
                });
            });
    }

    fn request_pages(&mut self, range: std::ops::Range<usize>) {
        if self.wanted == range {
            return;
        }
        self.pages.retain(|page, _| range.contains(page));
        let missing = range
            .clone()
            .filter(|page| !self.pages.contains_key(page))
            .collect();
        self.wanted = range;
        if self
            .renderer
            .as_ref()
            .is_some_and(|worker| worker.request.send(missing).is_err())
        {
            self.error = Some("The PDF could not be rendered.".into());
        }
    }

    fn paint_page(&self, ui: &egui::Ui, index: usize, rect: egui::Rect) {
        match self.pages.get(&index) {
            Some(Ok(texture)) => {
                let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
                ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
                if self.find {
                    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    let first = self.matches.partition_point(|hit| hit.page < index);
                    for (offset, hit) in self.matches[first..]
                        .iter()
                        .take_while(|hit| hit.page == index)
                        .enumerate()
                    {
                        let color = if self.active_match == Some(first + offset) {
                            Color32::YELLOW
                        } else {
                            Color32::from_rgb(255, 255, 100)
                        };
                        for bounds in &hit.bounds {
                            let target = egui::Rect::from_min_max(
                                rect.min + bounds.min.to_vec2() * rect.size(),
                                rect.min + bounds.max.to_vec2() * rect.size(),
                            );
                            painter.image(texture.id(), target, *bounds, color);
                        }
                    }
                }
            }
            state => {
                ui.painter().rect_filled(rect, 0.0, Color32::WHITE);
                let label = match state {
                    Some(Err(err)) => err.as_str(),
                    _ => "Loading page…",
                };
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::proportional(13.0),
                    super::INK,
                );
            }
        }
    }

    fn content(&mut self, ctx: &egui::Context, fullscreen: bool, show_gaps: bool) {
        let background = if fullscreen {
            Color32::BLACK
        } else {
            super::FACE
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(background))
            .show(ctx, |ui| {
                if let Some(error) = &self.error {
                    ui.centered_and_justified(|ui| ui.label(error));
                    return;
                }
                if self.page_count == 0 {
                    ui.centered_and_justified(|ui| ui.label("Loading PDF…"));
                    return;
                }

                let gap = if show_gaps { 12.0 } else { 0.0 };
                if self.last_gap != gap {
                    self.last_gap = gap;
                    self.jump = true;
                }
                let available = ui.available_size().max(Vec2::splat(1.0));
                let view_width = if self.continuous {
                    (available.x - ui.spacing().scroll.allocated_width()).max(1.0)
                } else {
                    available.x
                };
                let columns = self.columns.min(self.page_count);
                let selected_row = self.page / columns;
                let row_count = self.page_count.div_ceil(columns);
                let last = ((selected_row + 1) * columns).min(self.page_count);
                let row_aspect = |row: usize| {
                    let first = row * columns;
                    let last = (first + columns).min(self.page_count);
                    self.aspects[first..last]
                        .iter()
                        .copied()
                        .fold(0.0_f32, f32::max)
                };
                let width_fit =
                    ((view_width - (columns - 1) as f32 * gap) / columns as f32).max(1.0);
                let row_width = |aspect: f32| width_fit.min(available.y / aspect) * self.zoom;
                let spread_width = |width: f32| width * columns as f32 + gap * (columns - 1) as f32;
                let mut scroll =
                    egui::ScrollArea::new([self.zoom > 1.0, self.continuous || self.zoom > 1.0])
                        .auto_shrink([false, false]);
                let match_jump = self.match_jump.take();
                let jump = std::mem::take(&mut self.jump);
                if !self.continuous {
                    let aspect = row_aspect(selected_row);
                    let width = row_width(aspect);
                    let height = width * aspect;
                    let spread_width = spread_width(width);
                    self.request_pages((selected_row * columns)..last);
                    if let Some(bounds) = match_jump {
                        let page_height = width * self.aspects[self.page];
                        let y = bounds.center().y * page_height - available.y / 2.0;
                        scroll = scroll
                            .vertical_scroll_offset(y.clamp(0.0, (height - available.y).max(0.0)));
                    } else if jump {
                        scroll = scroll.scroll_offset(Vec2::ZERO);
                    }
                    scroll
                        .id_salt(("pdf_spread", &self.path, selected_row))
                        .show(ui, |ui| {
                            let size = Vec2::new(spread_width, height).max(available);
                            let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                            let left = area.center().x - spread_width / 2.0;
                            let top = area.center().y - height / 2.0;
                            for (column, index) in ((selected_row * columns)..last).enumerate() {
                                let position =
                                    egui::pos2(left + column as f32 * (width + gap), top);
                                self.paint_page(
                                    ui,
                                    index,
                                    egui::Rect::from_min_size(
                                        position,
                                        Vec2::new(width, width * self.aspects[index]),
                                    ),
                                );
                            }
                        });
                    return;
                }

                let mut offsets = Vec::with_capacity(row_count + 1);
                let mut widths = Vec::with_capacity(row_count);
                offsets.push(0.0);
                for row in 0..row_count {
                    let aspect = row_aspect(row);
                    let width = row_width(aspect);
                    widths.push(width);
                    offsets.push(offsets[row] + width * aspect + gap);
                }
                let content_height = offsets[row_count] - gap;
                let content_width = widths
                    .iter()
                    .map(|&width| spread_width(width))
                    .fold(view_width, f32::max);
                if jump {
                    let row_start = offsets[selected_row];
                    let y = match_jump.map_or(row_start, |bounds| {
                        row_start
                            + bounds.center().y * widths[selected_row] * self.aspects[self.page]
                            - ui.available_height() / 2.0
                    });
                    scroll = scroll.vertical_scroll_offset(
                        y.clamp(0.0, (content_height - ui.available_height()).max(0.0)),
                    );
                }
                scroll
                    .id_salt(("pdf_continuous", &self.path))
                    .show_viewport(ui, |ui, viewport| {
                        let size = Vec2::new(content_width, content_height);
                        let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                        let first = offsets
                            .partition_point(|&offset| offset <= viewport.min.y)
                            .saturating_sub(1)
                            .min(row_count - 1);
                        let end = offsets
                            .partition_point(|&offset| offset < viewport.max.y)
                            .clamp(first + 1, row_count);
                        if selected_row < first || selected_row >= end {
                            self.page = first * columns;
                        }
                        let requested = first.saturating_sub(1) * columns
                            ..((end + 1) * columns).min(self.page_count);
                        self.request_pages(requested);
                        for row in first.saturating_sub(1)..end {
                            let width = widths[row];
                            let left = area.center().x - spread_width(width) / 2.0;
                            let top = area.top() + offsets[row];
                            for column in 0..columns {
                                let index = row * columns + column;
                                if let Some(&aspect) = self.aspects.get(index) {
                                    let position =
                                        egui::pos2(left + column as f32 * (width + gap), top);
                                    self.paint_page(
                                        ui,
                                        index,
                                        egui::Rect::from_min_size(
                                            position,
                                            Vec2::new(width, width * aspect),
                                        ),
                                    );
                                }
                            }
                        }
                    });
            });
    }

    fn zoom_by(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor).clamp(0.25, 8.0);
        self.jump = true;
    }

    fn fit(&mut self) {
        self.zoom = 1.0;
        self.jump = true;
    }
}

impl super::App {
    pub(super) fn pdf_view(&mut self, ctx: &egui::Context) {
        use super::{Dialog, Mode};
        if let Some(pdf) = &mut self.pdf {
            pdf.pump(ctx);
        }
        if matches!(self.dialog, Dialog::None) {
            let open = ctx.input(|i| i.key_pressed(Key::Insert));
            let options = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::O));
            if open {
                self.open_file_dialog();
            }
            if options {
                self.open_options();
            }
            if ctx.input(|i| i.key_pressed(Key::F11)) {
                self.fullscreen ^= true;
            }
            let close = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Q));
            if close || self.pdf.as_mut().is_some_and(|pdf| pdf.keys(ctx)) {
                if self.fullscreen && !close {
                    self.fullscreen = false;
                } else {
                    self.back_to_browser();
                }
            }
        }
        if self.mode == Mode::Pdf {
            self.viewer_chrome(ctx, ctx.screen_rect().size());
        }
        if let Some(pdf) = &mut self.pdf {
            self.settings.pdf_double_page = pdf.columns == 2;
            self.settings.pdf_continuous = pdf.continuous;
            pdf.search_bar(ctx);
            pdf.content(ctx, self.fullscreen, self.settings.pdf_show_gaps);
        }
        if ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)) != self.fullscreen {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        }
    }

    pub(super) fn pdf_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        use super::{check_item, classic_menu};
        let item = |ui: &mut egui::Ui, text: &str, key: &str| {
            ui.add(egui::Button::new(text).shortcut_text(key)).clicked()
        };
        classic_menu(ui, "File", |ui| {
            if item(ui, "Open…", "Insert") {
                ui.close_menu();
                self.open_file_dialog();
            }
            if item(ui, "Close", "Ctrl+Q") || item(ui, "Browse…", "Esc") {
                ui.close_menu();
                self.back_to_browser();
            }
            ui.separator();
            if item(ui, "Exit", "Alt+X") {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        classic_menu(ui, "Edit", |ui| {
            if let Some(pdf) = &mut self.pdf {
                if item(ui, "Find…", "Ctrl+F") {
                    pdf.find = true;
                    pdf.focus_find = true;
                    ui.close_menu();
                }
            }
        });
        classic_menu(ui, "View", |ui| {
            if check_item(ui, "Toolbar", "", self.settings.viewer_toolbar) {
                self.settings.viewer_toolbar ^= true;
            }
            if check_item(ui, "Status Bar", "", self.settings.viewer_status) {
                self.settings.viewer_status ^= true;
            }
            ui.separator();
            if let Some(pdf) = &mut self.pdf {
                classic_menu(ui, "Page", |ui| {
                    if item(ui, "Next", "Page Down") {
                        pdf.step(true);
                        ui.close_menu();
                    }
                    if item(ui, "Previous", "Page Up") {
                        pdf.step(false);
                        ui.close_menu();
                    }
                    if item(ui, "First", "Home") {
                        pdf.go(0);
                        ui.close_menu();
                    }
                    if item(ui, "Last", "End") {
                        pdf.go(pdf.page_count.saturating_sub(1));
                        ui.close_menu();
                    }
                });
                if check_item(ui, "Single page", "Alt+1", pdf.columns == 1) {
                    pdf.set_columns(1);
                    ui.close_menu();
                }
                if check_item(ui, "Double page", "Alt+2", pdf.columns == 2) {
                    pdf.set_columns(2);
                    ui.close_menu();
                }
                if check_item(ui, "Continuous scrolling", "Alt+C", pdf.continuous) {
                    pdf.toggle_continuous();
                    ui.close_menu();
                }
                classic_menu(ui, "Zoom", |ui| {
                    if item(ui, "More", "+") {
                        pdf.zoom_by(1.25);
                        ui.close_menu();
                    }
                    if item(ui, "Less", "−") {
                        pdf.zoom_by(0.8);
                        ui.close_menu();
                    }
                    if item(ui, "Best Fit", "") {
                        pdf.fit();
                        ui.close_menu();
                    }
                });
            }
            if check_item(ui, "Full-screen", "F11", self.fullscreen) {
                self.fullscreen ^= true;
                ui.close_menu();
            }
        });
        classic_menu(ui, "Tools", |ui| {
            if item(ui, "Options…", "Ctrl+O") {
                ui.close_menu();
                self.open_options();
            }
        });
        self.help_menu(ui);
    }

    pub(super) fn pdf_toolbar(&mut self, ui: &mut egui::Ui) {
        use super::{bar_background, tool_button, tool_separator, Dialog};
        bar_background(ui);
        let mut browse = false;
        let mut options = false;
        let mut help = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            browse = tool_button(ui, "📁", "Browse", "Return to the browser (Esc)", false);
            tool_separator(ui);
            if let Some(pdf) = &mut self.pdf {
                if tool_button(
                    ui,
                    "⇞",
                    "Previous page in document",
                    "Previous page (Page Up)",
                    false,
                ) {
                    pdf.step(false);
                }
                if tool_button(
                    ui,
                    "⇟",
                    "Next page in document",
                    "Next page (Page Down)",
                    false,
                ) {
                    pdf.step(true);
                }
                let id = egui::Id::new("pdf_page_number");
                if !ui.memory(|m| m.has_focus(id)) {
                    pdf.page_input = (pdf.page + 1).to_string();
                }
                let response = ui
                    .add_enabled(
                        pdf.page_count > 0,
                        egui::TextEdit::singleline(&mut pdf.page_input)
                            .id(id)
                            .desired_width(39.0)
                            .horizontal_align(egui::Align::Center),
                    )
                    .on_hover_text("Type a page number and press Enter");
                if (response.has_focus() || response.lost_focus())
                    && ui.input(|i| i.key_pressed(Key::Enter))
                {
                    if let Ok(page) = pdf.page_input.trim().parse::<usize>() {
                        pdf.go(page.clamp(1, pdf.page_count.max(1)) - 1);
                    }
                }
                ui.label(format!(" / {} ", pdf.page_count));
                tool_separator(ui);
                if tool_button(ui, "🔍", "Zoom In", "Increase magnification (+)", false) {
                    pdf.zoom_by(1.25);
                }
                if tool_button(ui, "🔎", "Zoom Out", "Decrease magnification (−)", false) {
                    pdf.zoom_by(0.8);
                }
                if tool_button(
                    ui,
                    "⬚",
                    "Best Fit",
                    "Fit the page layout to the window",
                    pdf.zoom == 1.0,
                ) {
                    pdf.fit();
                }
                if tool_button(
                    ui,
                    "⛶",
                    "Full-screen",
                    "Toggle full-screen mode (F11)",
                    self.fullscreen,
                ) {
                    self.fullscreen ^= true;
                }
                tool_separator(ui);
                if tool_button(
                    ui,
                    "pdf_single",
                    "Single page",
                    "Show one page per row (Alt+1)",
                    pdf.columns == 1,
                ) {
                    pdf.set_columns(1);
                }
                if tool_button(
                    ui,
                    "pdf_double",
                    "Double page",
                    "Show two pages side by side (Alt+2)",
                    pdf.columns == 2,
                ) {
                    pdf.set_columns(2);
                }
                if tool_button(
                    ui,
                    "pdf_scroll",
                    "Continuous scrolling",
                    "Scroll through consecutive pages (Alt+C)",
                    pdf.continuous,
                ) {
                    pdf.toggle_continuous();
                }
                if tool_button(
                    ui,
                    "pdf_search",
                    "Find",
                    "Search PDF text (Ctrl+F)",
                    pdf.find,
                ) {
                    pdf.toggle_find();
                }
            }
            tool_separator(ui);
            options = tool_button(
                ui,
                "⚙",
                "Options",
                "Customize Picture Browser (Ctrl+O)",
                false,
            );
            help = tool_button(ui, "?", "Help", "Open help", false);
        });
        if browse {
            self.back_to_browser();
        }
        if options {
            self.open_options();
        }
        if help {
            self.dialog = Dialog::Help;
        }
    }

    pub(super) fn pdf_status(&self, ui: &mut egui::Ui) {
        if let Some(pdf) = &self.pdf {
            let pages = if pdf.page_count > 0 {
                format!("{}/{}", pdf.page + 1, pdf.page_count)
            } else {
                String::new()
            };
            let name = if self.settings.full_path {
                pdf.path.display().to_string()
            } else {
                super::files::display_name(&pdf.path)
            };
            super::status_bar(ui, &[pages, "PDF".into(), name], &[75.0, 60.0]);
        }
    }
}
