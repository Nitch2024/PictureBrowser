use djvu_rs::{Document, Page, Rotation};
use image::RgbaImage;
use std::path::Path;
use std::sync::OnceLock;

pub fn open(path: &Path) -> Result<Document, String> {
    Document::open(path).map_err(|error| error.to_string())
}

pub const VIEW_MAX_SIDE: u32 = 2400;

fn render_size(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    let scale = (f64::from(max_width) / f64::from(width))
        .min(f64::from(max_height) / f64::from(height))
        .min(1.0);
    (
        (f64::from(width) * scale).round().max(1.0) as u32,
        (f64::from(height) * scale).round().max(1.0) as u32,
    )
}

pub fn text_bounds(page: &Page<'_>, rect: &djvu_rs::text::Rect) -> egui::Rect {
    let width = page.display_width().max(1);
    let height = page.display_height().max(1);
    let (render_width, render_height) = render_size(width, height, VIEW_MAX_SIDE, VIEW_MAX_SIDE);
    // The compositor advances in sixteenths of a source pixel, rounding
    // each step down. Use that same grid for OCR boxes.
    let sampled_extent = |native: u32, output: u32| {
        let step = (u64::from(native) * 16 / u64::from(output)).max(1);
        (step * u64::from(output)) as f32 / 16.0
    };
    let project = |pixel: u32, native: u32, output: u32, flipped: bool| {
        let extent = sampled_extent(native, output);
        if flipped {
            1.0 - (native as f32 - pixel as f32) / extent
        } else {
            pixel as f32 / extent
        }
    };
    let flip_x = matches!(page.rotation(), Rotation::Cw90 | Rotation::Rot180);
    let flip_y = matches!(page.rotation(), Rotation::Ccw90 | Rotation::Rot180);
    let point = |x, y| egui::pos2(
        project(x, width, render_width, flip_x),
        project(y, height, render_height, flip_y),
    );
    egui::Rect::from_min_max(
        point(rect.x, rect.y),
        point(rect.x.saturating_add(rect.width), rect.y.saturating_add(rect.height)),
    ).intersect(egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)))
}

pub fn render(
    document: &Document,
    index: usize,
    max_width: u32,
    max_height: u32,
) -> Result<RgbaImage, String> {
    static DECODER_POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    let pool = DECODER_POOL.get_or_init(|| {
        let threads = std::thread::available_parallelism()
            .map_or(2, |count| (count.get() / 2).clamp(1, 12));
        rayon::ThreadPoolBuilder::new().num_threads(threads).build().ok()
    });
    let page = document.page(index).map_err(|error| error.to_string())?;
    let (native_width, native_height) = (page.display_width(), page.display_height());
    if native_width == 0 || native_height == 0 {
        return Err("This DjVu page has invalid dimensions.".into());
    }
    let (width, height) = render_size(native_width, native_height, max_width, max_height);
    let render = || page.render_to_size(width, height);
    let pixels = match pool {
        Some(pool) => pool.install(render),
        None => render(),
    }.map_err(|error| error.to_string())?;

    RgbaImage::from_raw(pixels.width, pixels.height, pixels.data)
        .ok_or_else(|| "Invalid rendered DjVu page.".into())
}

pub fn thumbnail(path: &Path, width: u32, height: u32) -> Result<(RgbaImage, String), String> {
    let document = open(path)?;
    let count = document.page_count();
    for index in 0..count {
        let Ok(image) = render(&document, index, width.max(512), height.max(512)) else { continue };
        if image.pixels().any(|pixel| pixel.0[..3] != [255, 255, 255]) {
            let image = image::DynamicImage::ImageRgba8(image)
                .thumbnail(width.max(1), height.max(1)).into_rgba8();
            let unit = if count == 1 { "page" } else { "pages" };
            return Ok((image, format!("DjVu, {count} {unit}")));
        }
    }
    Err("The DjVu document has no visible pages.".into())
}
