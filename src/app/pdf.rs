use super::pdf_text::{self, normalize, PageText, TextMatch};
use crate::comic_archive::ComicArchive;
use crate::comic_filters::ComicOptions;
use egui::{Color32, Key, TextureHandle, Vec2};
use hayro::hayro_interpret::{InterpreterSettings, TransformExt};
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

const MAX_PAGE_PIXELS: f32 = 2400.0;
const DJVU_RESIZE_SETTLE: Duration = Duration::from_millis(120);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PageRequest {
    index: usize,
    display_size: Option<[u32; 2]>,
    auto_levels: bool,
    sharpen: bool,
    thicken_text: bool,
}

impl PageRequest {
    fn preview(index: usize) -> Self {
        Self {
            index,
            display_size: None,
            auto_levels: false,
            sharpen: false,
            thicken_text: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct DjvuLayout {
    viewport: Vec2,
    pixels_per_point: f32,
    zoom: f32,
    columns: usize,
    continuous: bool,
    gap: f32,
    texture_limit: u32,
}

struct ComicSpread {
    pages: Vec<(usize, f32, bool)>,
    size: Vec2,
}

impl ComicSpread {
    fn requests(
        &self,
        options: ComicOptions,
        pixels_per_point: f32,
        max_side: f32,
    ) -> Vec<PageRequest> {
        let mut requests: Vec<_> = self
            .pages
            .iter()
            .map(|&(index, width, known)| {
                let display_size = (known && (options.auto_levels || options.sharpen)).then(|| {
                    let extent = Vec2::new(width, self.size.y) * pixels_per_point;
                    let scale = (max_side / extent.max_elem()).min(1.0);
                    [extent.x, extent.y].map(|side| (side * scale).round().max(1.0) as u32)
                });
                PageRequest {
                    index,
                    display_size,
                    auto_levels: options.auto_levels && display_size.is_some(),
                    sharpen: options.sharpen && display_size.is_some(),
                    thicken_text: false,
                }
            })
            .collect();
        requests.sort_unstable_by_key(|request| request.index);
        requests
    }
}

struct WebLink {
    bounds: egui::Rect,
    url: url::Url,
}

fn djvu_web_links(document: &djvu_rs::Document, index: usize, page: &djvu_rs::Page<'_>) -> Vec<WebLink> {
    use djvu_rs::{annotation::Shape, Rotation};

    let links = document.inner().page(index).and_then(|page| page.hyperlinks()).unwrap_or_default();
    let width = f64::from(page.width().max(1));
    let height = f64::from(page.height().max(1));
    let unit = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    let project = |x: f64, y: f64| {
        let (x, y) = (x / width, 1.0 - y / height);
        let (x, y) = match page.rotation() {
            Rotation::None => (x, y),
            Rotation::Cw90 => (1.0 - y, x),
            Rotation::Ccw90 => (y, 1.0 - x),
            Rotation::Rot180 => (1.0 - x, 1.0 - y),
        };
        egui::pos2(x as f32, y as f32)
    };
    links.into_iter().filter_map(|link| {
        let url = url::Url::parse(&link.url).ok()?;
        if !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        let rect = match link.shape {
            Shape::Rect(rect) | Shape::Oval(rect) | Shape::Text(rect) => rect,
            _ => return None,
        };
        let (x, y) = (f64::from(rect.x), f64::from(rect.y));
        let bounds = egui::Rect::from_two_pos(
            project(x, y),
            project(x + f64::from(rect.width), y + f64::from(rect.height)),
        ).intersect(unit);
        bounds.is_positive().then_some(WebLink { bounds, url })
    }).collect()
}

fn page_web_links(page: &hayro::hayro_syntax::page::Page<'_>) -> Vec<WebLink> {
    use hayro::hayro_syntax::object::{Array, Dict, Name, Rect, String as PdfString};

    let Some(annotations) = page.raw().get::<Array>(b"Annots") else { return Vec::new() };
    let (width, height) = page.render_dimensions();
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    let transform = page.initial_transform(true).to_kurbo();
    let page_bounds = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    annotations.filter_iter::<Dict>().filter_map(|annotation| {
        if annotation.get::<Name>(b"Subtype")?.as_ref() != b"Link"
            || annotation.get::<i32>(b"F").unwrap_or(0) & (2 | 32) != 0
        {
            return None;
        }
        let action = annotation.get::<Dict>(b"A")?;
        if action.get::<Name>(b"S")?.as_ref() != b"URI" {
            return None;
        }
        let uri = action.get::<PdfString>(b"URI")?;
        let url = url::Url::parse(std::str::from_utf8(uri.as_bytes()).ok()?).ok()?;
        if !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        let rect = annotation.get::<Rect>(b"Rect")?;
        let rect = transform.transform_rect_bbox(hayro::kurbo::Rect::new(
            rect.x0, rect.y0, rect.x1, rect.y1,
        ));
        let bounds = egui::Rect::from_min_max(
            egui::pos2(rect.x0 as f32 / width, rect.y0 as f32 / height),
            egui::pos2(rect.x1 as f32 / width, rect.y1 as f32 / height),
        ).intersect(page_bounds);
        bounds.is_positive().then_some(WebLink { bounds, url })
    }).collect()
}

enum PageEvent {
    Open { aspects: Vec<f32>, web_links: Vec<Vec<WebLink>> },
    Rendered(PageRequest, Option<f32>, Result<egui::ColorImage, String>),
    Failed(String),
}

#[cfg(test)]
#[test]
fn pdf_web_link_uses_page_coordinates_and_ignores_local_files() {
    use std::io::Write;

    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 400] /Annots [4 0 R 5 0 R] >>",
        "<< /Subtype /Link /Rect [20 280 100 360] /A << /S /URI /URI (https://example.com/) >> >>",
        "<< /Subtype /Link /Rect [20 20 100 40] /A << /S /URI /URI (file:///example) >> >>",
    ];
    let mut bytes = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(bytes.len());
        writeln!(bytes, "{} 0 obj\n{object}\nendobj", i + 1).unwrap();
    }
    let xref = bytes.len();
    writeln!(bytes, "xref\n0 {}\n0000000000 65535 f ", objects.len() + 1).unwrap();
    for offset in offsets {
        writeln!(bytes, "{offset:010} 00000 n ").unwrap();
    }
    writeln!(bytes, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF", objects.len() + 1).unwrap();

    let document = Pdf::new(bytes).unwrap();
    let page = document.pages().iter().next().unwrap();
    let links = page_web_links(page);
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].url.as_str(), "https://example.com/");
    assert_eq!(links[0].bounds, egui::Rect::from_min_max(egui::pos2(0.1, 0.1), egui::pos2(0.5, 0.3)));
}

struct Renderer {
    request: Sender<Vec<PageRequest>>,
    results: Receiver<PageEvent>,
}

impl Renderer {
    fn render_djvu(
        path: &std::path::Path,
        requests: Receiver<Vec<PageRequest>>,
        send: impl Fn(PageEvent) -> bool,
    ) -> Result<(), String> {
        let document = crate::djvu::open(path)?;
        if document.page_count() == 0 {
            return Err("The DjVu document contains no pages.".into());
        }
        let (aspects, web_links) = (0..document.page_count()).map(|index| {
            document.page(index).map_or_else(
                |_| (1.0, Vec::new()),
                |page| {
                    let aspect = page.display_height().max(1) as f32 / page.display_width().max(1) as f32;
                    (aspect.clamp(0.025, 40.0), djvu_web_links(&document, index, &page))
                },
            )
        }).unzip();
        if !send(PageEvent::Open { aspects, web_links }) {
            return Ok(());
        }
        let mut pending = VecDeque::new();
        loop {
            if let Some(latest) = requests.try_iter().last() {
                pending = latest.into();
            }
            let Some(request): Option<PageRequest> = pending.pop_front() else {
                let Ok(next) = requests.recv() else { return Ok(()) };
                pending = next.into();
                continue;
            };
            let side = crate::djvu::VIEW_MAX_SIDE;
            let [width, height] = request.display_size.unwrap_or([side, side]);
            let result = crate::djvu::render_for_display(&document, request.index, width, height, request.thicken_text)
                .map(|image| super::to_color_image(&image));
            if !send(PageEvent::Rendered(request, None, result)) {
                return Ok(());
            }
        }
    }

    fn start_comic(path: PathBuf, ctx: egui::Context, options: ComicOptions) -> Self {
        let (request, jobs) = mpsc::channel::<Vec<PageRequest>>();
        let (events, results) = mpsc::channel();
        std::thread::spawn(move || {
            let send = |event| {
                let sent = events.send(event).is_ok();
                ctx.request_repaint();
                sent
            };
            let work = || -> Result<(), String> {
                let mut archive = ComicArchive::open(&path)?;
                if !send(PageEvent::Open { aspects: vec![0.0; archive.len()], web_links: Vec::new() }) {
                    return Ok(());
                }
                let mut pending = VecDeque::new();
                let mut decoded: VecDeque<(usize, image::RgbaImage)> = VecDeque::new();
                let mut completed = None;
                loop {
                    let completed_now = completed.take();
                    if let Some(latest) = jobs.try_iter().last() {
                        // A page turn can promote a prefetch just before it finishes.
                        pending = latest
                            .into_iter()
                            .filter(|job| Some(*job) != completed_now)
                            .collect();
                    }
                    let Some(request) = pending.pop_front() else {
                        let Ok(next) = jobs.recv() else {
                            return Ok(());
                        };
                        pending = next.into();
                        continue;
                    };
                    let mut aspect = None;
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let index = request.index;
                        let page = if let Some(position) =
                            decoded.iter().position(|(page, _)| *page == index)
                        {
                            decoded.remove(position).unwrap()
                        } else {
                            let (mut image, format) = archive.page(index)?;
                            options.prepare_page(&mut image, format);
                            (index, image)
                        };
                        aspect = Some(page.1.height() as f32 / page.1.width() as f32);
                        decoded.push_front(page);
                        decoded.truncate(6);
                        const DECODED_CACHE_BYTES: usize = 64 * 1024 * 1024;
                        let mut cache_bytes: usize =
                            decoded.iter().map(|(_, page)| page.as_raw().len()).sum();
                        while cache_bytes > DECODED_CACHE_BYTES && decoded.len() > 1 {
                            cache_bytes -= decoded.pop_back().unwrap().1.as_raw().len();
                        }
                        let (_, source) = &decoded[0];
                        let effects = ComicOptions {
                            auto_levels: request.auto_levels,
                            sharpen: request.sharpen,
                            ..options
                        };
                        let page = effects.render(source, request.display_size);
                        let size = [page.width() as usize, page.height() as usize];
                        Ok(egui::ColorImage::from_rgba_unmultiplied(
                            size,
                            page.as_raw(),
                        ))
                    }))
                    .unwrap_or_else(|_| Err("This comic page could not be rendered.".into()));
                    if !send(PageEvent::Rendered(request, aspect, result)) {
                        return Ok(());
                    }
                    completed = Some(request);
                }
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .unwrap_or_else(|_| Err("The comic archive could not be read.".into()));
            if let Err(error) = result {
                send(PageEvent::Failed(format!(
                    "Could not open the comic: {error}"
                )));
            }
        });
        Self { request, results }
    }

    fn start(path: PathBuf, ctx: egui::Context) -> Self {
        let (request, pages) = mpsc::channel::<Vec<PageRequest>>();
        let (events, results) = mpsc::channel();
        std::thread::spawn(move || {
            let send = |event| {
                let sent = events.send(event).is_ok();
                ctx.request_repaint();
                sent
            };
            let djvu = crate::decode::is_djvu(&path);
            let format = if djvu { "DjVu" } else { "PDF" };
            let render_document = || -> Result<(), String> {
                if djvu {
                    return Self::render_djvu(&path, pages, &send);
                }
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
                let web_links = pages_in_document.iter().map(page_web_links).collect();
                if !send(PageEvent::Open { aspects, web_links }) {
                    return Ok(());
                }

                let interpreter = InterpreterSettings::default();
                let render_settings = RenderSettings::default();
                let mut pending = VecDeque::new();
                loop {
                    if let Some(latest) = pages.try_iter().last() {
                        pending = latest.into();
                    }
                    let Some(request) = pending.pop_front() else {
                        let Ok(next) = pages.recv() else {
                            return Ok(());
                        };
                        pending = next.into();
                        continue;
                    };
                    if let Some(page) = pages_in_document.get(request.index) {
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
                        if !send(PageEvent::Rendered(request, None, result)) {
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
                        "Could not open the {format}: {error}"
                    )));
                }
                Err(_) => {
                    send(PageEvent::Failed(format!("The {format} could not be rendered.")));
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

enum DocumentAction {
    Close,
    OpenNeighbor { forward: bool },
}

pub(super) struct PdfView {
    pub(super) path: PathBuf,
    comic: Option<ComicOptions>,
    comic_waiting: bool,
    comic_backwards: bool,
    renderer: Option<Renderer>,
    page: usize,
    page_count: usize,
    start_at_end: bool,
    aspects: Vec<f32>,
    web_links: Vec<Vec<WebLink>>,
    pages: HashMap<usize, Result<TextureHandle, String>>,
    wanted: std::ops::Range<usize>,
    comic_requests: Vec<PageRequest>,
    comic_rendered: HashMap<usize, PageRequest>,
    djvu_layout: Option<(DjvuLayout, Instant)>,
    djvu_requests: Vec<PageRequest>,
    djvu_rendered: HashMap<usize, PageRequest>,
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
            comic: None,
            comic_waiting: false,
            comic_backwards: false,
            renderer: None,
            page: 0,
            page_count: 0,
            start_at_end: false,
            aspects: Vec::new(),
            web_links: Vec::new(),
            pages: HashMap::new(),
            wanted: 0..0,
            comic_requests: Vec::new(),
            comic_rendered: HashMap::new(),
            djvu_layout: None,
            djvu_requests: Vec::new(),
            djvu_rendered: HashMap::new(),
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

    pub(super) fn comic(path: PathBuf, options: ComicOptions) -> Self {
        let mut view = Self::new(path, false, false);
        view.comic = Some(options);
        view
    }

    pub(super) fn busy(&self) -> bool {
        if self.comic.is_some() {
            return self.comic_waiting;
        }
        (!self.pages.contains_key(&self.page) && self.error.is_none())
            || self.text_pending.is_some()
    }

    fn go(&mut self, page: usize) {
        if page >= self.page_count || page == self.page {
            return;
        }
        if self.comic.is_some() {
            self.comic_backwards = page < self.page;
        }
        self.page = page;
        self.jump = true;
    }

    fn pump(&mut self, ctx: &egui::Context) {
        let renderer = self.renderer.get_or_insert_with(|| match self.comic {
            Some(options) => Renderer::start_comic(self.path.clone(), ctx.clone(), options),
            None => Renderer::start(self.path.clone(), ctx.clone()),
        });
        for event in renderer.results.try_iter() {
            match event {
                PageEvent::Open { aspects, web_links } => {
                    self.page_count = aspects.len();
                    self.web_links = web_links;
                    let last_page = self.page_count.saturating_sub(1);
                    if std::mem::take(&mut self.start_at_end) {
                        self.page = last_page;
                        self.jump = true;
                        self.comic_backwards = self.comic.is_some();
                    } else {
                        self.page = self.page.min(last_page);
                    }
                    if self.aspects.len() != aspects.len() || self.comic.is_none() {
                        self.aspects = aspects;
                    }
                }
                PageEvent::Rendered(request, aspect, result)
                    if self.wanted.contains(&request.index) =>
                {
                    let page = request.index;
                    if crate::decode::is_djvu(&self.path) {
                        if !self.djvu_requests.contains(&request) {
                            continue;
                        }
                        if result.is_err() && self.pages.get(&page).is_some_and(Result::is_ok) {
                            self.djvu_rendered.insert(page, request);
                            continue;
                        }
                        self.djvu_rendered.insert(page, request);
                    }
                    if self.comic.is_some() {
                        self.aspects[page] = aspect.unwrap_or(-1.0);
                        self.comic_rendered.insert(page, request);
                    }
                    self.pages.insert(
                        page,
                        result.map(|image| {
                            ctx.load_texture(
                                format!("document:page:{page}"),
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
                        self.search_error = Some("The document text could not be extracted.".into());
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
                .unwrap_or_else(|_| Err("The document text could not be extracted.".into()));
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

    fn document_row(&self, page: usize) -> usize {
        if self.columns == 2 && crate::decode::is_djvu(&self.path) && page > 0 {
            let last = self.page_count - 1;
            if page == last {
                return 1 + (last - 1).div_ceil(2);
            }
            return 1 + (page - 1) / 2;
        }
        page / self.columns
    }

    fn document_row_pages(&self, row: usize) -> std::ops::Range<usize> {
        if self.columns == 2 && crate::decode::is_djvu(&self.path) {
            let last = self.page_count.saturating_sub(1);
            if row == 0 {
                return 0..self.page_count.min(1);
            }
            let start = (1 + (row - 1) * 2).min(last);
            let end = if start == last { self.page_count } else { (start + 2).min(last) };
            return start..end;
        }
        let start = (row * self.columns).min(self.page_count);
        start..(start + self.columns).min(self.page_count)
    }

    fn step_target(&self, forward: bool) -> Option<usize> {
        let page = if let Some(options) = self.comic {
            if forward {
                self.page + self.comic_spread_len(self.page, options)
            } else {
                self.previous_comic_page(self.page, options)?
            }
        } else {
            let row = self.document_row(self.page);
            if forward {
                self.document_row_pages(row).end
            } else {
                self.document_row_pages(row.checked_sub(1)?).start
            }
        };
        (page < self.page_count).then_some(page)
    }

    fn step(&mut self, forward: bool) -> bool {
        let Some(page) = self.step_target(forward) else { return false };
        self.go(page);
        true
    }

    fn keys(&mut self, ctx: &egui::Context, load_neighbors: bool) -> Option<DocumentAction> {
        if self.comic.is_none()
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, Key::F))
        {
            self.find = true;
            self.focus_find = true;
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            if self.find {
                self.find = false;
            } else {
                return Some(DocumentAction::Close);
            }
        }
        if self.find && ctx.input(|input| input.key_pressed(Key::F3)) {
            self.next_match(ctx.input(|input| input.modifiers.shift));
        }
        if !ctx.wants_keyboard_input() {
            return ctx.input(|input| {
                if input.modifiers.alt {
                    if let Some(comic) = &mut self.comic {
                        if input.key_pressed(Key::Num1) {
                            comic.auto_dual = false;
                            self.jump = true;
                        }
                        if input.key_pressed(Key::Num2) {
                            comic.auto_dual = true;
                            self.jump = true;
                        }
                        return None;
                    }
                    if input.key_pressed(Key::Num1) {
                        self.set_columns(1);
                    }
                    if input.key_pressed(Key::Num2) {
                        self.set_columns(2);
                    }
                    if input.key_pressed(Key::C) {
                        self.toggle_continuous();
                    }
                    return None;
                }
                let rtl = self.comic.is_some_and(|comic| comic.right_to_left);
                for (forward, arrow, page_key) in [
                    (false, if rtl { Key::ArrowRight } else { Key::ArrowLeft }, Key::PageUp),
                    (true, if rtl { Key::ArrowLeft } else { Key::ArrowRight }, Key::PageDown),
                ] {
                    let arrow_pressed = input.key_pressed(arrow);
                    if arrow_pressed || input.key_pressed(page_key) {
                        if !self.step(forward) && arrow_pressed && input.modifiers.is_none() && load_neighbors && self.page_count > 0 {
                            return Some(DocumentAction::OpenNeighbor { forward });
                        }
                    }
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
                None
            });
        }
        None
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
            .map(PageRequest::preview)
            .collect();
        self.wanted = range;
        self.send_requests(missing);
    }

    fn request_djvu_pages(
        &mut self,
        ui: &egui::Ui,
        visible_rows: std::ops::Range<usize>,
        rows: &[std::ops::Range<usize>],
        row_heights: &[f32],
        layout: DjvuLayout,
        thicken_text: bool,
    ) {
        let now = Instant::now();
        let (previous, ready_at) = self.djvu_layout.get_or_insert((layout, now));
        if *previous != layout {
            *previous = layout;
            *ready_at = now + DJVU_RESIZE_SETTLE;
        }
        if let Some(delay) = ready_at.checked_duration_since(now).filter(|delay| !delay.is_zero()) {
            ui.ctx().request_repaint_after(delay);
            return;
        }
        let first = visible_rows.start.saturating_sub(1);
        let end = (visible_rows.end + 1).min(rows.len());
        let nearby = rows[first].start..rows[end - 1].end;
        let requests: Vec<_> = visible_rows.clone()
            .chain(visible_rows.end..end)
            .chain((first..visible_rows.start).rev())
            .flat_map(|row| {
                rows[row].clone().map(move |index| (row, index))
            })
            .map(|(row, index)| {
                let height = row_heights[row];
                let size = Vec2::new(height / self.aspects[index], height) * layout.pixels_per_point;
                let limit = layout.texture_limit.min(crate::djvu::VIEW_MAX_SIDE) as f32;
                let scale = (limit / size.x.max(size.y)).min(1.0);
                let size = (size * scale).round().max(Vec2::splat(1.0));
                PageRequest {
                    display_size: Some([size.x as u32, size.y as u32]),
                    thicken_text,
                    ..PageRequest::preview(index)
                }
            })
            .collect();
        if self.djvu_requests == requests {
            return;
        }
        self.pages.retain(|page, _| nearby.contains(page));
        self.djvu_rendered.retain(|page, _| nearby.contains(page));
        let missing = requests.iter().copied()
            .filter(|request| self.djvu_rendered.get(&request.index) != Some(request))
            .collect();
        self.wanted = nearby;
        self.djvu_requests = requests;
        self.send_requests(missing);
    }

    fn request_comic_pages(&mut self, shown: &[PageRequest], nearby: &[PageRequest]) {
        let range = self.page.saturating_sub(2)..(self.page + 4).min(self.page_count);
        let wants_final = |index| {
            shown
                .iter()
                .chain(nearby)
                .any(|request| request.index == index)
        };
        // Render what is on screen first, then finish neighboring spreads, then
        // fill in useful nearby previews.
        let mut previews: Vec<_> = range.clone().filter(|&index| !wants_final(index)).collect();
        previews.sort_by_key(|&index| {
            (
                index.abs_diff(self.page),
                (index < self.page) != self.comic_backwards,
            )
        });
        let requests: Vec<_> = shown
            .iter()
            .chain(nearby)
            .copied()
            .chain(previews.into_iter().map(PageRequest::preview))
            .collect();
        if self.comic_requests == requests {
            return;
        }
        self.pages.retain(|index, _| range.contains(index));
        self.comic_rendered.retain(|index, _| range.contains(index));
        self.wanted = range;
        let missing = requests
            .iter()
            .copied()
            .filter(|job| {
                self.comic_rendered
                    .get(&job.index)
                    .is_none_or(|rendered| wants_final(job.index) && rendered != job)
            })
            .collect();
        self.comic_requests = requests;
        self.send_requests(missing);
    }

    fn send_requests(&mut self, missing: Vec<PageRequest>) {
        if self
            .renderer
            .as_ref()
            .is_some_and(|worker| worker.request.send(missing).is_err())
        {
            self.error = Some("The document could not be rendered.".into());
        }
    }

    fn paint_page(&self, ui: &egui::Ui, index: usize, rect: egui::Rect) {
        let rect = if crate::decode::is_djvu(&self.path) {
            let scale = ui.ctx().pixels_per_point();
            egui::Rect::from_min_size(
                (rect.min * scale).round() / scale,
                (rect.size() * scale).round().max(Vec2::splat(1.0)) / scale,
            )
        } else {
            rect
        };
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
                if let Some(links) = self.web_links.get(index) {
                    for (link_index, link) in links.iter().enumerate() {
                        let hit_area = egui::Rect::from_min_max(
                            rect.min + link.bounds.min.to_vec2() * rect.size(),
                            rect.min + link.bounds.max.to_vec2() * rect.size(),
                        ).intersect(ui.clip_rect());
                        if !hit_area.is_positive() {
                            continue;
                        }
                        let response = ui.interact(
                            hit_area,
                            ui.id().with(("pdf web link", &self.path, index, link_index)),
                            egui::Sense::click(),
                        ).on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(link.url.as_str());
                        if response.clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(link.url.as_str()));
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

    fn comic_spread_len(&self, page: usize, options: ComicOptions) -> usize {
        let portrait = |index| self.aspects.get(index).is_some_and(|&aspect| aspect > 1.0);
        if options.auto_dual && page > 0 && portrait(page) && portrait(page + 1) {
            2
        } else {
            1
        }
    }

    fn previous_comic_page(&self, page: usize, options: ComicOptions) -> Option<usize> {
        let preceding = page.checked_sub(1)?;
        let pair = preceding.saturating_sub(1);
        Some(if self.comic_spread_len(pair, options) == 2 {
            pair
        } else {
            preceding
        })
    }

    fn comic_spread(
        &self,
        page: usize,
        options: ComicOptions,
        available: Vec2,
    ) -> Option<ComicSpread> {
        let &aspect = self.aspects.get(page)?;
        if aspect == 0.0
            || (options.auto_dual
                && page > 0
                && aspect > 1.0
                && self.aspects.get(page + 1) == Some(&0.0))
        {
            return None;
        }
        let count = self.comic_spread_len(page, options);
        let mut pages: Vec<_> = (page..page + count)
            .map(|index| {
                let aspect = self.aspects[index];
                let known = aspect > 0.0;
                (
                    index,
                    if known {
                        aspect.recip().clamp(0.025, 40.0)
                    } else {
                        0.7
                    },
                    known,
                )
            })
            .collect();
        if options.right_to_left {
            pages.reverse();
        }
        let total_width: f32 = pages.iter().map(|(_, width, _)| *width).sum();
        let height = (available.x / total_width).min(available.y) * self.zoom;
        for (_, width, _) in &mut pages {
            *width *= height;
        }
        Some(ComicSpread {
            pages,
            size: Vec2::new(height * total_width, height),
        })
    }

    fn comic_spread_ready(&self, shown: &[PageRequest]) -> bool {
        shown
            .iter()
            .all(|request| self.comic_rendered.get(&request.index) == Some(request))
    }

    fn comic_content(&mut self, ctx: &egui::Context, fullscreen: bool, options: ComicOptions) {
        let bg = if fullscreen {
            Color32::BLACK
        } else {
            super::FACE
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(bg))
            .show(ctx, |ui| {
                if let Some(error) = &self.error {
                    self.comic_waiting = false;
                    ui.centered_and_justified(|ui| ui.label(error));
                    return;
                }
                if self.page_count == 0 {
                    self.comic_waiting = true;
                    ui.centered_and_justified(|ui| ui.label("Loading comic…"));
                    return;
                }
                let page = self.page;
                let available = ui.available_size().max(Vec2::splat(1.0));
                let Some(layout) = self.comic_spread(page, options, available) else {
                    self.request_comic_pages(&[], &[]);
                    self.comic_waiting = true;
                    ui.centered_and_justified(|ui| ui.label("Loading pages…"));
                    return;
                };
                let count = layout.pages.len();
                let spread = layout.size;
                let pixels_per_point = ui.ctx().pixels_per_point();
                let max_texture = ui.input(|input| input.max_texture_side) as f32;
                let max_side = max_texture
                    .min((available.max_elem() * pixels_per_point).ceil().max(2560.0))
                    .min(4096.0);
                let shown = layout.requests(options, pixels_per_point, max_side);
                let previous = self.previous_comic_page(page, options);
                let next = Some(page + count);
                let in_reading_order = if self.comic_backwards {
                    [previous, next]
                } else {
                    [next, previous]
                };
                let mut nearby = Vec::new();
                for index in in_reading_order.into_iter().flatten() {
                    if let Some(neighbor) = self.comic_spread(index, options, available) {
                        for request in neighbor.requests(options, pixels_per_point, max_side) {
                            // A page-number jump can make adjacent layouts overlap.
                            // Keep the visible page's texture at its current size.
                            if !shown
                                .iter()
                                .chain(&nearby)
                                .any(|job| job.index == request.index)
                            {
                                nearby.push(request);
                            }
                        }
                    }
                }
                self.request_comic_pages(&shown, &nearby);
                // Prefetched textures may have no display filters, or may
                // have been rendered for a different size or filter selection.
                self.comic_waiting = !self.comic_spread_ready(&shown);
                if self.comic_waiting {
                    ui.centered_and_justified(|ui| ui.label("Preparing pages…"));
                    return;
                }
                let mut scroll = egui::ScrollArea::new([self.zoom > 1.0, self.zoom > 1.0])
                    .id_salt(("comic_spread", &self.path, page));
                if std::mem::take(&mut self.jump) {
                    scroll = scroll.scroll_offset(Vec2::ZERO);
                }
                scroll.show(ui, |ui| {
                    let (area, _) =
                        ui.allocate_exact_size(available.max(spread), egui::Sense::hover());
                    let origin = area.center() - spread / 2.0;
                    let mut x = origin.x;
                    let mut seam = origin.x;
                    for (column, (index, width, _)) in layout.pages.into_iter().enumerate() {
                        if column == 1 {
                            seam = x;
                        }
                        self.paint_page(
                            ui,
                            index,
                            egui::Rect::from_min_size(
                                egui::pos2(x, origin.y),
                                Vec2::new(width, spread.y),
                            ),
                        );
                        x += width;
                    }
                    if count == 2 && options.shadow {
                        let extent = (spread.x * 0.035).min(24.0);
                        let mut mesh = egui::Mesh::default();
                        for (x, alpha) in [(seam - extent, 0), (seam, 85), (seam + extent, 0)] {
                            let color = Color32::from_black_alpha(alpha);
                            mesh.colored_vertex(egui::pos2(x, origin.y), color);
                            mesh.colored_vertex(egui::pos2(x, origin.y + spread.y), color);
                        }
                        mesh.indices.extend([0, 1, 2, 2, 1, 3, 2, 3, 4, 4, 3, 5]);
                        ui.painter().add(egui::Shape::mesh(mesh));
                    }
                });
            });
    }

    fn comic_tools(&mut self, ui: &mut egui::Ui) -> Option<bool> {
        let mut options = self.comic?;
        let previous = options;
        let (direction_icon, direction_label) = if options.right_to_left {
            ("comic_rtl", "Right to left")
        } else {
            ("comic_ltr", "Left to right")
        };
        if super::tool_button(
            ui,
            direction_icon,
            direction_label,
            "Switch reading direction",
            false,
        ) {
            options.right_to_left ^= true;
        }
        for (value, icon, title, tip) in [
            (
                &mut options.auto_dual,
                "comic_dual",
                "Auto dual page",
                "Pair portrait pages, keeping covers and landscape pages single",
            ),
            (
                &mut options.shadow,
                "comic_shadow",
                "Page shadow",
                "Draw a shadow down the center of a two-page spread",
            ),
            (
                &mut options.deblock,
                "comic_deblock",
                "Deblocking",
                "Reduce JPEG block boundaries",
            ),
            (
                &mut options.auto_levels,
                "comic_contrast",
                "Auto contrast",
                "Adjust brightness and contrast using the scanned paper and ink levels",
            ),
            (
                &mut options.sharpen,
                "comic_sharpen",
                "Adaptive sharpen",
                "Sharpen at the displayed page size while limiting halos and halftone noise",
            ),
        ] {
            if super::tool_button(ui, icon, title, tip, *value) {
                *value ^= true;
            }
        }
        if options.filters() != previous.filters() {
            self.comic_requests.clear();
            if options.deblock != previous.deblock {
                self.renderer = None;
                self.pages.clear();
                self.wanted = 0..0;
                self.comic_rendered.clear();
                self.error = None;
            }
            ui.ctx().request_repaint();
        }
        self.jump |= options != previous;
        self.comic = Some(options);
        (options.right_to_left != previous.right_to_left).then_some(options.right_to_left)
    }

    fn content(&mut self, ctx: &egui::Context, fullscreen: bool, show_gaps: bool, thicken_text: bool) {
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
                    ui.centered_and_justified(|ui| ui.label("Loading document…"));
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
                let selected_row = self.document_row(self.page);
                let row_count = self.document_row(self.page_count - 1) + 1;
                let rows: Vec<_> = (0..row_count).map(|row| self.document_row_pages(row)).collect();
                let djvu = crate::decode::is_djvu(&self.path);
                let row_columns = |row: usize| if djvu { rows[row].len() } else { columns };
                let row_aspect = |row: usize| {
                    self.aspects[rows[row].clone()].iter().copied().fold(0.0_f32, f32::max)
                };
                let row_width_units = |row: usize, aspect: f32| {
                    if djvu {
                        rows[row].clone().map(|page| aspect / self.aspects[page]).sum::<f32>()
                    } else {
                        row_columns(row) as f32
                    }
                };
                let row_metrics: Vec<_> = (0..row_count).map(|row| {
                    let aspect = row_aspect(row);
                    let gaps = (row_columns(row) - 1) as f32 * gap;
                    let units = row_width_units(row, aspect);
                    let fit = ((view_width - gaps) / units).max(1.0);
                    let width = fit.min(available.y / aspect) * self.zoom;
                    (width, width * aspect, width * units + gaps)
                }).collect();
                let row_heights: Vec<_> = row_metrics.iter().map(|&(_, height, _)| height).collect();
                let djvu_layout = DjvuLayout {
                    viewport: available,
                    pixels_per_point: ctx.pixels_per_point(),
                    zoom: self.zoom,
                    columns,
                    continuous: self.continuous,
                    gap,
                    texture_limit: ctx.input(|input| input.max_texture_side) as u32,
                };
                let mut scroll =
                    egui::ScrollArea::new([self.zoom > 1.0, self.continuous || self.zoom > 1.0])
                        .auto_shrink([false, false]);
                let match_jump = self.match_jump.take();
                let jump = std::mem::take(&mut self.jump);
                if !self.continuous {
                    let (width, height, spread_width) = row_metrics[selected_row];
                    let visible = rows[selected_row].clone();
                    if djvu {
                        self.request_djvu_pages(ui, selected_row..selected_row + 1, &rows, &row_heights, djvu_layout, thicken_text);
                    } else {
                        self.request_pages(visible);
                    }
                    if let Some(bounds) = match_jump {
                        let page_height = if djvu { height } else { width * self.aspects[self.page] };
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
                            let mut left = area.center().x - spread_width / 2.0;
                            let top = area.center().y - height / 2.0;
                            for index in rows[selected_row].clone() {
                                let (page_width, page_height) = if djvu {
                                    (height / self.aspects[index], height)
                                } else {
                                    (width, width * self.aspects[index])
                                };
                                self.paint_page(ui, index, egui::Rect::from_min_size(
                                    egui::pos2(left, top), Vec2::new(page_width, page_height),
                                ));
                                left += page_width + gap;
                            }
                        });
                    return;
                }

                let mut offsets = Vec::with_capacity(row_count + 1);
                offsets.push(0.0);
                for &(_, height, _) in &row_metrics {
                    offsets.push(offsets.last().unwrap() + height + gap);
                }
                let content_height = offsets[row_count] - gap;
                let content_width = row_metrics.iter().map(|&(_, _, spread)| spread).fold(view_width, f32::max);
                if jump {
                    let row_start = offsets[selected_row];
                    let y = match_jump.map_or(row_start, |bounds| {
                        row_start
                            + bounds.center().y * if djvu { row_heights[selected_row] } else { row_metrics[selected_row].0 * self.aspects[self.page] }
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
                            self.page = rows[first].start;
                        }
                        if djvu {
                            self.request_djvu_pages(ui, first..end, &rows, &row_heights, djvu_layout, thicken_text);
                        } else {
                            self.request_pages(first.saturating_sub(1) * columns
                                ..((end + 1) * columns).min(self.page_count));
                        }
                        for row in first.saturating_sub(1)..end {
                            let (width, height, spread) = row_metrics[row];
                            let mut left = area.center().x - spread / 2.0;
                            let top = area.top() + offsets[row];
                            for index in rows[row].clone() {
                                let aspect = self.aspects[index];
                                let (page_width, page_height) = if djvu {
                                    (height / aspect, height)
                                } else {
                                    (width, width * aspect)
                                };
                                self.paint_page(ui, index, egui::Rect::from_min_size(
                                    egui::pos2(left, top), Vec2::new(page_width, page_height),
                                ));
                                left += page_width + gap;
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
    pub(super) fn show_document(&mut self, path: &std::path::Path, start_at_end: bool) {
        let mut document = if crate::decode::is_fixed_page_document(path) {
            PdfView::new(path.to_path_buf(), self.settings.pdf_double_page, self.settings.pdf_continuous)
        } else {
            let path = std::fs::canonicalize(path).map(super::strip_verbatim).unwrap_or_else(|_| path.to_path_buf());
            let options = self.settings.comic_options(&path);
            PdfView::comic(path, options)
        };
        document.start_at_end = start_at_end;
        self.pdf = Some(document);
        self.mode = super::Mode::Pdf;
    }

    pub(super) fn adjacent_viewable(&self, path: &std::path::Path, forward: bool, wrap: bool) -> Option<PathBuf> {
        let folder = path.parent()?;
        let listing;
        let (entries, index) = if let Some(&index) = self.index_of.get(path) {
            (&self.entries[..], index)
        } else {
            let mut all = crate::files::list(folder, self.settings.show_hidden, false).ok()?;
            crate::files::sort(&mut all, self.settings.sort_by, self.settings.sort_reverse);
            let index = all.iter().position(|entry| entry.path == path)?;
            listing = all;
            (&listing[..], index)
        };
        let (images, pdfs, comics) = if crate::decode::is_fixed_page_document(path) {
            let mixed = !self.settings.pdf_filter_out;
            (mixed, true, mixed)
        } else if crate::comic_archive::is_comic(path) {
            let mixed = !self.settings.comic_filter_out;
            (mixed, mixed, true)
        } else {
            (true, !self.settings.pdf_filter_out, !self.settings.comic_filter_out)
        };
        let can_view = |entry: &&crate::files::Entry| {
            if entry.is_dir {
                return false;
            }
            if crate::decode::is_fixed_page_document(path) && self.settings.pdf_filter_out {
                return crate::decode::is_pdf(&entry.path) && crate::decode::is_pdf(path)
                    || crate::decode::is_djvu(&entry.path) && crate::decode::is_djvu(path);
            }
            images && entry.format.is_some()
                || pdfs && crate::decode::is_fixed_page_document(&entry.path)
                || comics && crate::comic_archive::is_comic(&entry.path)
        };
        let before = &entries[..index];
        let after = &entries[index + 1..];
        let neighbor = if forward {
            after.iter().find(can_view).or_else(|| wrap.then(|| before.iter().find(can_view)).flatten())
        } else {
            before.iter().rev().find(can_view).or_else(|| wrap.then(|| after.iter().rev().find(can_view)).flatten())
        };
        neighbor.map(|entry| entry.path.clone())
    }

    fn open_document_neighbor(&mut self, forward: bool) {
        let Some(document) = &self.pdf else { return };
        let Some(path) = self.adjacent_viewable(&document.path, forward, false) else { return };
        if crate::decode::is_paged_document(&path) {
            self.show_document(&path, !forward);
            return;
        }
        let (fullscreen, on_top) = (self.fullscreen, self.on_top);
        self.open_viewer_at(&path);
        self.fullscreen = fullscreen;
        self.on_top = on_top;
    }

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
            let action = if close {
                Some(DocumentAction::Close)
            } else {
                self.pdf.as_mut().and_then(|pdf| {
                    let load_neighbors = if pdf.comic.is_some() {
                        self.settings.comic_load_neighbors
                    } else {
                        self.settings.pdf_load_neighbors
                    };
                    pdf.keys(ctx, load_neighbors)
                })
            };
            match action {
                Some(DocumentAction::Close) if self.fullscreen && !close => self.fullscreen = false,
                Some(DocumentAction::Close) => self.back_to_browser(),
                Some(DocumentAction::OpenNeighbor { forward }) => self.open_document_neighbor(forward),
                None => {}
            }
        }
        if self.mode == Mode::Pdf {
            self.viewer_chrome(ctx, ctx.screen_rect().size());
        }
        if let Some(pdf) = &mut self.pdf {
            if pdf.renderer.is_none() {
                pdf.pump(ctx);
            }
            if let Some(options) = pdf.comic {
                self.settings.comic = ComicOptions {
                    right_to_left: self.settings.comic.right_to_left,
                    ..options
                };
                pdf.comic_content(ctx, self.fullscreen, options);
            } else {
                self.settings.pdf_double_page = pdf.columns == 2;
                self.settings.pdf_continuous = pdf.continuous;
                pdf.search_bar(ctx);
                pdf.content(ctx, self.fullscreen, self.settings.pdf_show_gaps, self.settings.djvu_thicken_text);
            }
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
        if let Some(pdf) = self.pdf.as_mut().filter(|pdf| pdf.comic.is_none()) {
            classic_menu(ui, "Edit", |ui| {
                if item(ui, "Find…", "Ctrl+F") {
                    pdf.find = true;
                    pdf.focus_find = true;
                    ui.close_menu();
                }
            });
        }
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
                if pdf.comic.is_none() {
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
                if pdf.comic.is_some() {
                    if let Some(right_to_left) = pdf.comic_tools(ui) {
                        self.settings
                            .comic_reading_directions
                            .insert(pdf.path.clone(), right_to_left);
                    }
                } else {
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
                        "Search document text (Ctrl+F)",
                        pdf.find,
                    ) {
                        pdf.toggle_find();
                    }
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
            let format = pdf.path.extension().map_or_else(String::new, |ext| {
                ext.to_string_lossy().to_ascii_uppercase()
            });
            super::status_bar(ui, &[pages, format, name], &[75.0, 60.0]);
        }
    }
}

#[cfg(test)]
mod comic_display_tests {
    use super::*;

    #[test]
    fn comic_waits_for_layout_and_both_final_page_textures() {
        let options = ComicOptions {
            auto_dual: true,
            sharpen: true,
            ..Default::default()
        };
        let mut view = PdfView::comic(PathBuf::from("test.cbz"), options);
        view.page = 1;
        view.page_count = 3;
        view.aspects = vec![1.5, 1.5, 0.0];
        assert!(view
            .comic_spread(view.page, options, Vec2::new(960.0, 600.0))
            .is_none());

        view.aspects[2] = 1.5;
        assert!(view
            .comic_spread(view.page, options, Vec2::new(960.0, 600.0))
            .is_some());
        assert_eq!(view.comic_spread_len(view.page, options), 2);
        let expected = [1, 2].map(|index| PageRequest {
            index,
            display_size: Some([800, 1200]),
            auto_levels: true,
            sharpen: true,
            thicken_text: false,
        });
        view.comic_rendered.insert(1, PageRequest::preview(1));
        view.comic_rendered.insert(
            2,
            PageRequest {
                sharpen: false,
                thicken_text: false,
                ..expected[1]
            },
        );
        assert!(!view.comic_spread_ready(&expected));
        view.comic_rendered.insert(1, expected[0]);
        assert!(!view.comic_spread_ready(&expected));
        view.comic_rendered.insert(2, expected[1]);
        assert!(view.comic_spread_ready(&expected));
    }
}
