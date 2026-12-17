use egui::{pos2, Rect};
use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::{
    interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, RenderContent, SoftMask,
};
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{BezPath, Rect as PdfRect};
use std::ops::Range;
use std::path::Path;

pub(super) fn normalize(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(super) struct TextMatch {
    pub page: usize,
    pub bounds: Vec<Rect>,
}

struct GlyphSpan {
    bytes: Range<usize>,
    bounds: Rect,
}

#[derive(Default)]
pub(super) struct PageText {
    text: String,
    glyphs: Vec<GlyphSpan>,
}

impl PageText {
    pub(super) fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    pub(super) fn matches(&self, page: usize, query: &str) -> Vec<TextMatch> {
        let length = query.len();
        self.text
            .match_indices(query)
            .map(move |(start, _)| {
                let end = start + length;
                let first = self
                    .glyphs
                    .partition_point(|glyph| glyph.bytes.end <= start);
                let mut bounds: Vec<Rect> = Vec::new();
                for glyph in self.glyphs[first..]
                    .iter()
                    .take_while(|glyph| glyph.bytes.start < end)
                {
                    let rect = glyph.bounds;
                    if let Some(previous) = bounds.last_mut() {
                        let overlap =
                            previous.bottom().min(rect.bottom()) - previous.top().max(rect.top());
                        let gap =
                            (rect.left() - previous.right()).max(previous.left() - rect.right());
                        if overlap > 0.55 * previous.height().min(rect.height())
                            && gap < 0.85 * previous.height().min(rect.height())
                        {
                            *previous = previous.union(rect);
                            continue;
                        }
                    }
                    bounds.push(rect);
                }
                TextMatch { page, bounds }
            })
            .filter(|hit| !hit.bounds.is_empty())
            .collect()
    }

    fn space(&mut self) {
        if !self.text.is_empty() && !self.text.ends_with(' ') {
            self.text.push(' ');
        }
    }
}

struct TextDevice {
    width: f32,
    height: f32,
    last: Option<PdfRect>,
    page: PageText,
}

impl<'a> Device<'a> for TextDevice {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            let unicode = glyph.as_unicode();
            let mut single = [0; 4];
            let text = match unicode.as_ref() {
                Some(BfString::Char(ch)) => ch.encode_utf8(&mut single),
                Some(BfString::String(text)) => text.as_str(),
                None => {
                    self.page.space();
                    continue;
                }
            };
            let text = normalize(text);
            if text.is_empty() {
                self.page.space();
                continue;
            }
            let advance = match &**glyph {
                Glyph::Outline(glyph) => glyph.advance_width(),
                Glyph::Type3(glyph) => glyph.advance_width(),
            }
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(500.0);

            let transform = props.transform * glyph.transform();
            let bounds =
                transform.transform_rect_bbox(PdfRect::new(0.0, -205.0, f64::from(advance), 805.0));
            if !bounds.is_finite() || bounds.is_zero_area() {
                self.page.space();
                continue;
            }
            if let Some(last) = self.last {
                let height = bounds.height().min(last.height());
                let overlap = bounds.y1.min(last.y1) - bounds.y0.max(last.y0);
                if overlap < 0.55 * height
                    || bounds.x0 - last.x1 > 0.2 * height
                    || last.x0 - bounds.x1 > 0.7 * height
                {
                    self.page.space();
                }
            }
            let rect = Rect::from_min_max(
                pos2(
                    bounds.x0 as f32 / self.width,
                    bounds.y0 as f32 / self.height,
                ),
                pos2(
                    bounds.x1 as f32 / self.width,
                    bounds.y1 as f32 / self.height,
                ),
            )
            .intersect(Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
            if rect.is_positive() {
                let start = self.page.text.len();
                self.page.text.push_str(&text);
                self.page.glyphs.push(GlyphSpan {
                    bytes: start..self.page.text.len(),
                    bounds: rect,
                });
                self.last = Some(bounds);
            }
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

pub(super) fn index(path: &Path, mut send: impl FnMut(PageText) -> bool) -> Result<(), String> {
    if crate::decode::is_djvu(path) {
        let document = crate::djvu::open(path)?;
        for index in 0..document.page_count() {
            let mut result = PageText::default();
            if let Ok(page) = document.page(index) {
                if let Ok(Some(layer)) = page.text_layer() {
                    let width = page.display_width().max(1);
                    let height = page.display_height().max(1);
                    let layer = layer.transform(page.width(), page.height(), page.rotation(), width, height);
                    for zone in &layer.zones {
                        add_djvu_zone(&mut result, zone, width as f32, height as f32);
                    }
                    if result.is_empty() {
                        let bounds = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        add_djvu_text(&mut result, &layer.text, bounds);
                    }
                }
            }
            if !send(result) {
                break;
            }
        }
        return Ok(());
    }
    let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
    let pdf = Pdf::new(bytes).map_err(|err| format!("{err:?}"))?;
    let cache = InterpreterCache::new();
    let settings = InterpreterSettings {
        render_content: RenderContent::PAGE,
        ..Default::default()
    };
    for page in pdf.pages().iter() {
        let (width, height) = page.render_dimensions();
        let mut device = TextDevice {
            width,
            height,
            last: None,
            page: PageText::default(),
        };
        if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 {
            let mut context = Context::new(
                page.initial_transform(true).to_kurbo(),
                PdfRect::new(0.0, 0.0, width.into(), height.into()),
                &cache,
                page.xref(),
                settings.clone(),
            );
            interpret_page(page, &mut context, &mut device);
        }
        if !send(device.page) {
            break;
        }
    }
    Ok(())
}

fn add_djvu_zone(result: &mut PageText, zone: &djvu_rs::TextZone, width: f32, height: f32) {
    if zone.children.is_empty() || zone.kind == djvu_rs::text::TextZoneKind::Word {
        let x = zone.rect.x as f32 / width;
        let y = zone.rect.y as f32 / height;
        let bounds = Rect::from_min_max(
            pos2(x, y),
            pos2(x + zone.rect.width as f32 / width, y + zone.rect.height as f32 / height),
        ).intersect(Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
        add_djvu_text(result, &zone.text, bounds);
    } else {
        for child in &zone.children {
            add_djvu_zone(result, child, width, height);
        }
    }
}

fn add_djvu_text(result: &mut PageText, text: &str, bounds: Rect) {
    let text = normalize(&text.replace(|ch: char| ch.is_control(), " "));
    if text.is_empty() || !bounds.is_positive() {
        return;
    }
    result.space();
    let start = result.text.len();
    result.text.push_str(&text);
    result.glyphs.push(GlyphSpan { bytes: start..result.text.len(), bounds });
}
