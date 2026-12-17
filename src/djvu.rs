use djvu_rs::Document;
use image::RgbaImage;
use std::path::Path;
use std::sync::OnceLock;

pub fn open(path: &Path) -> Result<Document, String> {
    Document::open(path).map_err(|error| error.to_string())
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
    let scale = (f64::from(max_width) / f64::from(native_width))
        .min(f64::from(max_height) / f64::from(native_height))
        .min(1.0);
    let width = (f64::from(native_width) * scale).round().max(1.0) as u32;
    let height = (f64::from(native_height) * scale).round().max(1.0) as u32;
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
