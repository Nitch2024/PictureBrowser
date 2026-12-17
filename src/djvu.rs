use djvu_rs::{Document, Page};
use image::RgbaImage;
use std::path::Path;

pub fn open(path: &Path) -> Result<Document, String> {
    Document::open(path).map_err(|error| error.to_string())
}

pub fn render(page: &Page<'_>, max_width: u32, max_height: u32) -> Result<RgbaImage, String> {
    let (width, height) = (page.display_width(), page.display_height());
    if width == 0 || height == 0 {
        return Err("This DjVu page has invalid dimensions.".into());
    }
    let scale = (f64::from(max_width) / f64::from(width))
        .min(f64::from(max_height) / f64::from(height))
        .min(1.0);
    let width = (f64::from(width) * scale).round().max(1.0) as u32;
    let height = (f64::from(height) * scale).round().max(1.0) as u32;
    let pixels = page.render_to_size(width, height).map_err(|error| error.to_string())?;
    RgbaImage::from_raw(pixels.width, pixels.height, pixels.data)
        .ok_or_else(|| "Invalid rendered DjVu page.".into())
}

pub fn thumbnail(path: &Path, width: u32, height: u32) -> Result<(RgbaImage, String), String> {
    let document = open(path)?;
    let count = document.page_count();
    for index in 0..count {
        let Ok(page) = document.page(index) else { continue };
        let Ok(image) = render(&page, width.max(512), height.max(512)) else { continue };
        if image.pixels().any(|pixel| pixel.0[..3] != [255, 255, 255]) {
            let image = image::DynamicImage::ImageRgba8(image)
                .thumbnail(width.max(1), height.max(1)).into_rgba8();
            let unit = if count == 1 { "page" } else { "pages" };
            return Ok((image, format!("DjVu, {count} {unit}")));
        }
    }
    Err("The DjVu document has no visible pages.".into())
}
