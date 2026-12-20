use djvu_rs::{Document, Page, Rotation};
use image::RgbaImage;
use rayon::prelude::*;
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
    let project = |pixel: u32, native: u32, flipped: bool| {
        let position = pixel as f32 / native as f32;
        if flipped {
            1.0 - position
        } else {
            position
        }
    };
    let flip_x = matches!(page.rotation(), Rotation::Cw90 | Rotation::Rot180);
    let flip_y = matches!(page.rotation(), Rotation::Ccw90 | Rotation::Rot180);
    let point = |x, y| egui::pos2(project(x, width, flip_x), project(y, height, flip_y));
    egui::Rect::from_min_max(
        point(rect.x, rect.y),
        point(
            rect.x.saturating_add(rect.width),
            rect.y.saturating_add(rect.height),
        ),
    )
    .intersect(egui::Rect::from_min_max(
        egui::Pos2::ZERO,
        egui::pos2(1.0, 1.0),
    ))
}

pub fn render(
    document: &Document,
    index: usize,
    max_width: u32,
    max_height: u32,
) -> Result<RgbaImage, String> {
    render_page(document, index, max_width, max_height, false, false)
}

pub fn render_for_display(
    document: &Document,
    index: usize,
    width: u32,
    height: u32,
    thicken_text: bool,
) -> Result<RgbaImage, String> {
    render_page(document, index, width, height, true, thicken_text)
}

fn render_page(
    document: &Document,
    index: usize,
    max_width: u32,
    max_height: u32,
    for_display: bool,
    thicken_text: bool,
) -> Result<RgbaImage, String> {
    static DECODER_POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    let pool = DECODER_POOL.get_or_init(|| {
        let threads =
            std::thread::available_parallelism().map_or(2, |count| (count.get() / 2).clamp(1, 12));
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .ok()
    });
    let page = document.page(index).map_err(|error| error.to_string())?;
    let (native_width, native_height) = (page.display_width(), page.display_height());
    if native_width == 0 || native_height == 0 {
        return Err("This DjVu page has invalid dimensions.".into());
    }
    let (width, height) = if for_display && max_width <= native_width && max_height <= native_height
    {
        (max_width, max_height)
    } else {
        render_size(native_width, native_height, max_width, max_height)
    };
    let bilevel = page.is_bilevel();
    let native_resize =
        (native_width, native_height) != (width, height) && (for_display || !bilevel);
    let render = || {
        let pixels = if native_resize {
            // Filter the complete page so fine strokes contribute partial
            // coverage. Fall back to the scaled mask if a bilevel page is too
            // large to composite at native resolution.
            match page.render() {
                Err(djvu_rs::Error::Render(djvu_rs::djvu_render::RenderError::ResourceLimit(
                    _,
                ))) if bilevel => page.render_to_size(width, height),
                result => result,
            }
        } else {
            page.render_to_size(width, height)
        }
        .map_err(|error| error.to_string())?;
        let image = RgbaImage::from_raw(pixels.width, pixels.height, pixels.data)
            .ok_or("Invalid rendered DjVu page.")?;
        if thicken_text && bilevel && image.dimensions() == (native_width, native_height) {
            return Ok(thicken_bilevel(&image, width, height));
        }
        if image.dimensions() == (width, height) {
            return Ok(image);
        }
        let mut output = RgbaImage::new(width, height);
        fast_image_resize::Resizer::new()
            .resize(&image, &mut output, None)
            .map_err(|error| error.to_string())?;
        Ok(output)
    };
    match pool {
        Some(pool) => pool.install(render),
        None => render(),
    }
}

const COVERAGE_SAMPLES: usize = 4;
const INK_EXPANSION: f32 = 0.25;

fn coverage_axis(source: usize, output: usize) -> Vec<[(usize, usize, f32); COVERAGE_SAMPLES]> {
    let scale = source as f32 / output as f32;
    (0..output)
        .map(|pixel| {
            std::array::from_fn(|sample| {
                let offset = (sample as f32 + 0.5) / COVERAGE_SAMPLES as f32;
                let position =
                    ((pixel as f32 + offset) * scale - 0.5).clamp(0.0, (source - 1) as f32);
                let first = position as usize;
                (first, (first + 1).min(source - 1), position - first as f32)
            })
        })
        .collect()
}

fn thicken_bilevel(image: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    let (source_width, source_height) = (image.width() as usize, image.height() as usize);
    let mut field = vec![0.0; source_width * source_height];
    let ink: Vec<_> = image
        .as_raw()
        .chunks_exact(4)
        .map(|pixel| pixel[0] < 128)
        .collect();

    // In a cell crossing an edge, each corner is at most one diagonal step
    // from the opposite color. Farther distances cannot change coverage.
    field
        .par_chunks_mut(source_width)
        .enumerate()
        .for_each(|(y, row)| {
            let up = y.saturating_sub(1) * source_width;
            let middle = y * source_width;
            let down = (y + 1).min(source_height - 1) * source_width;
            for (x, distance) in row.iter_mut().enumerate() {
                let left = x.saturating_sub(1);
                let right = (x + 1).min(source_width - 1);
                let dark = ink[middle + x];
                let magnitude = if [middle + left, middle + right, up + x, down + x]
                    .into_iter()
                    .any(|offset| ink[offset] != dark)
                {
                    0.5
                } else {
                    std::f32::consts::SQRT_2 - 0.5
                };
                *distance = if dark { magnitude } else { -magnitude };
            }
        });

    let x_samples = coverage_axis(source_width, width as usize);
    let y_samples = coverage_axis(source_height, height as usize);
    let mut output = RgbaImage::new(width, height);
    output
        .as_mut()
        .par_chunks_mut(width as usize * 4)
        .zip(y_samples)
        .for_each(|(row, ys)| {
            for (pixel, xs) in row.chunks_exact_mut(4).zip(&x_samples) {
                let mut dark = 0;
                for (y0, y1, ty) in ys {
                    let upper = y0 * source_width;
                    let lower = y1 * source_width;
                    for &(x0, x1, tx) in xs {
                        let a = field[upper + x0] * (1.0 - tx) + field[upper + x1] * tx;
                        let b = field[lower + x0] * (1.0 - tx) + field[lower + x1] * tx;
                        dark += usize::from(a * (1.0 - ty) + b * ty >= -INK_EXPANSION);
                    }
                }
                let count = COVERAGE_SAMPLES * COVERAGE_SAMPLES;
                let gray = (255 - (255 * dark + count / 2) / count) as u8;
                pixel.copy_from_slice(&[gray, gray, gray, 255]);
            }
        });
    output
}

pub fn thumbnail(path: &Path, width: u32, height: u32) -> Result<(RgbaImage, String), String> {
    let document = open(path)?;
    let count = document.page_count();
    for index in 0..count {
        let Ok(image) = render(&document, index, width.max(512), height.max(512)) else {
            continue;
        };
        if image.pixels().any(|pixel| pixel.0[..3] != [255, 255, 255]) {
            let image = image::DynamicImage::ImageRgba8(image)
                .thumbnail(width.max(1), height.max(1))
                .into_rgba8();
            let unit = if count == 1 { "page" } else { "pages" };
            return Ok((image, format!("DjVu, {count} {unit}")));
        }
    }
    Err("The DjVu document has no visible pages.".into())
}
