
use image::{AnimationDecoder, ImageDecoder, RgbaImage};
use std::io::{BufReader, Cursor};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Jpeg,
    Gif,
    Bmp,
    Tga,
    Pcx,
    Tiff,
    Png,
    Ico,
    Pnm,
    Psd,
    Dds,
    Hdr,
    Qoi,
    Webp,
    Avif,
    Jxl,
    Heic,
    Svg,
}

impl Format {
    pub const EXTENSIONS: &[(&str, Format)] = &[
        ("jpg jpeg jpe jfif", Format::Jpeg),
        ("gif", Format::Gif),
        ("bmp dib rle", Format::Bmp),
        ("tga targa", Format::Tga),
        ("pcx", Format::Pcx),
        ("tif tiff", Format::Tiff),
        ("png", Format::Png),
        ("ico cur", Format::Ico),
        ("pbm pgm ppm pnm pam", Format::Pnm),
        ("psd", Format::Psd),
        ("dds", Format::Dds),
        ("hdr", Format::Hdr),
        ("qoi", Format::Qoi),
        ("webp", Format::Webp),
        ("avif", Format::Avif),
        ("jxl", Format::Jxl),
        ("heic heif hif", Format::Heic),
        ("svg svgz", Format::Svg),
    ];

    pub fn from_path(path: &Path) -> Option<Format> {
        let extension = path.extension()?.to_str()?;
        Self::EXTENSIONS.iter().find_map(|(extensions, format)| {
            extensions.split_whitespace().any(|ext| ext.eq_ignore_ascii_case(extension)).then_some(*format)
        })
    }

    fn image_format(self) -> Option<image::ImageFormat> {
        use image::ImageFormat as F;
        Some(match self {
            Format::Jpeg => F::Jpeg,
            Format::Gif => F::Gif,
            Format::Bmp => F::Bmp,
            Format::Tga => F::Tga,
            Format::Tiff => F::Tiff,
            Format::Png => F::Png,
            Format::Ico => F::Ico,
            Format::Pnm => F::Pnm,
            Format::Dds => F::Dds,
            Format::Hdr => F::Hdr,
            Format::Qoi => F::Qoi,
            Format::Webp => F::WebP,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Format::Jpeg => "JPEG",
            Format::Gif => "GIF",
            Format::Bmp => "BMP",
            Format::Tga => "Targa",
            Format::Pcx => "PCX",
            Format::Tiff => "TIFF",
            Format::Png => "PNG",
            Format::Ico => "Icon",
            Format::Pnm => "PNM",
            Format::Psd => "Photoshop",
            Format::Dds => "DDS",
            Format::Hdr => "Radiance HDR",
            Format::Qoi => "QOI",
            Format::Webp => "WebP",
            Format::Avif => "AVIF",
            Format::Jxl => "JPEG XL",
            Format::Heic => "HEIC",
            Format::Svg => "SVG",
        }
    }
}

pub fn is_image(path: &Path) -> bool {
    Format::from_path(path).is_some()
}

pub struct Decoded {
    pub frames: Vec<(RgbaImage, u32)>,
    pub format: Format,
    pub depth: &'static str,
    pub decoder: &'static str,
    pub own_size: Option<(u32, u32)>,
}

impl Decoded {
    pub fn size(&self) -> (u32, u32) {
        self.own_size.or_else(|| self.frames.first().map(|(f, _)| f.dimensions())).unwrap_or((0, 0))
    }
    pub fn properties(&self) -> String {
        let (w, h) = self.size();
        format!("{w}x{h}x{}", self.depth)
    }
}

fn depth_of(ct: image::ColorType) -> &'static str {
    use image::ColorType::*;
    match ct {
        L8 | L16 => "256",
        La8 | La16 => "256+",
        Rgb8 | Rgb16 | Rgb32F => "16M",
        _ => "16M+",
    }
}

pub fn image_properties(path: &Path) -> Result<String, String> {
    let format = Format::from_path(path).ok_or("not an image file")?;
    if let Some(format_hint) = format.image_format() {
        if let Ok(mut reader) = image::ImageReader::open(path).and_then(|reader| reader.with_guessed_format()) {
            if reader.format().is_none() {
                reader.set_format(format_hint);
            }
            if let Ok(decoder) = reader.into_decoder() {
                let (width, height) = decoder.dimensions();
                let depth = depth_of(decoder.color_type());
                return Ok(format!("{width}x{height}x{depth}"));
            }
        }
    }
    decode_thumb(path, 1, 1).map(|(_, props)| props)
}

pub fn decode_full(path: &Path) -> Result<Decoded, String> {
    let format = Format::from_path(path).ok_or_else(|| "not an image file".to_string())?;
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if format == Format::Svg {
        return svg(path, &bytes, None);
    }
    decode_bytes(path, &bytes, format, true)
}

const SVG_VIEW_MIN: f32 = 2048.0;
const SVG_VIEW_MAX: f32 = 8192.0;

fn svg_fonts() -> std::sync::Arc<resvg::usvg::fontdb::Database> {
    static FONTS: std::sync::OnceLock<std::sync::Arc<resvg::usvg::fontdb::Database>> = std::sync::OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = resvg::usvg::fontdb::Database::new();
            db.load_system_fonts();
            db.set_sans_serif_family("Segoe UI");
            std::sync::Arc::new(db)
        })
        .clone()
}

fn svg(path: &Path, bytes: &[u8], fit: Option<(u32, u32)>) -> Result<Decoded, String> {
    let mut opt = resvg::usvg::Options { resources_dir: path.parent().map(Path::to_path_buf), ..Default::default() };
    opt.fontdb = svg_fonts();
    let tree = resvg::usvg::Tree::from_data(bytes, &opt).map_err(|e| e.to_string())?;
    let size = tree.size();
    let (w, h) = (size.width().max(1.0), size.height().max(1.0));
    let s = match fit {
        Some((mw, mh)) => (mw as f32 / w).min(mh as f32 / h),
        None => (SVG_VIEW_MIN / w.max(h)).max(1.0).min(SVG_VIEW_MAX / w.max(h)),
    };
    let (pw, ph) = (((w * s).round() as u32).max(1), ((h * s).round() as u32).max(1));
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph).ok_or("drawing too large")?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(pw as f32 / w, ph as f32 / h), &mut pixmap.as_mut());
    let mut data = pixmap.take();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    let img = RgbaImage::from_raw(pw, ph, data).ok_or("bad drawing size")?;
    let own_size = Some((w.round().max(1.0) as u32, h.round().max(1.0) as u32));
    Ok(Decoded { frames: vec![(img, 0)], format: Format::Svg, depth: "16M+", decoder: "resvg (Rust, vector)", own_size })
}

fn decode_bytes(path: &Path, bytes: &[u8], format: Format, animate: bool) -> Result<Decoded, String> {
    let one = |img: RgbaImage, depth: &'static str, decoder: &'static str| Decoded { frames: vec![(img, 0)], format, depth, decoder, own_size: None };
    let primary: Result<Decoded, String> = match format {
        Format::Avif => crate::avif::decode(bytes).map(|i| one(i, "16M+", "rav1d (Rust AV1)")),
        Format::Heic => crate::wic::decode(path).map(|i| one(i, "16M", "Windows HEIF codec")),
        Format::Pcx => decode_pcx(bytes).map(|(img, depth)| one(img, depth, "pcx (Rust)")),
        Format::Jxl => (|| {
            let dec = jxl_oxide::integration::JxlDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
            let ct = dec.color_type();
            let img = image::DynamicImage::from_decoder(dec).map_err(|e| e.to_string())?;
            Ok(one(img.to_rgba8(), depth_of(ct), "jxl-oxide (Rust)"))
        })(),
        Format::Gif if animate => (|| {
            let dec = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
            let frames = dec.into_frames().collect_frames().map_err(|e| e.to_string())?;
            animated(frames, format, "256", "image-gif (Rust)")
        })(),
        Format::Webp if animate => (|| {
            let dec = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
            if dec.has_animation() {
                let frames = dec.into_frames().collect_frames().map_err(|e| e.to_string())?;
                animated(frames, format, "16M+", "image-webp (Rust)")
            } else {
                let ct = dec.color_type();
                let img = image::DynamicImage::from_decoder(dec).map_err(|e| e.to_string())?;
                Ok(one(img.to_rgba8(), depth_of(ct), "image-webp (Rust)"))
            }
        })(),
        _ => (|| {
            let mut reader = image::ImageReader::new(BufReader::new(Cursor::new(bytes))).with_guessed_format().map_err(|e| e.to_string())?;
            if reader.format().is_none() {
                if let Some(f) = format.image_format() {
                    reader.set_format(f);
                }
            }
            let dec = reader.into_decoder().map_err(|e| e.to_string())?;
            let ct = dec.color_type();
            let img = image::DynamicImage::from_decoder(dec).map_err(|e| e.to_string())?;
            Ok(one(img.to_rgba8(), depth_of(ct), "image (Rust)"))
        })(),
    };
    match primary {
        Ok(d) => Ok(d),
        Err(first) => match crate::wic::decode(path) {
            Ok(img) if format != Format::Heic => Ok(one(img, "16M+", "Windows imaging codec")),
            _ => Err(first),
        },
    }
}

fn decode_pcx(bytes: &[u8]) -> Result<(RgbaImage, &'static str), String> {
    let mut reader = pcx::Reader::from_mem(bytes).map_err(|err| err.to_string())?;
    let (width, height) = reader.dimensions();
    let (width, height) = (u32::from(width), u32::from(height));
    let mut limits = image::Limits::default();
    limits.reserve(u64::from(width) * u64::from(height) * 4).map_err(|err| err.to_string())?;
    let mut image = RgbaImage::new(width, height);
    if let Some(colors) = reader.palette_length() {
        let mut palette = [0; 256 * 3];
        reader.get_palette(&mut palette).map_err(|err| err.to_string())?;
        let mut indices = vec![0; width as usize];
        for row in image.rows_mut() {
            reader.next_row_paletted(&mut indices).map_err(|err| err.to_string())?;
            for (pixel, &index) in row.zip(&indices) {
                let offset = usize::from(index) * 3;
                *pixel = image::Rgba([palette[offset], palette[offset + 1], palette[offset + 2], 255]);
            }
        }
        let depth = match colors { 2 => "2", 4 => "4", 8 => "8", 16 => "16", _ => "256" };
        Ok((image, depth))
    } else {
        let mut rgb = vec![0; width as usize * 3];
        for row in image.rows_mut() {
            reader.next_row_rgb(&mut rgb).map_err(|err| err.to_string())?;
            for (pixel, color) in row.zip(rgb.chunks_exact(3)) {
                *pixel = image::Rgba([color[0], color[1], color[2], 255]);
            }
        }
        Ok((image, "16M"))
    }
}

fn animated(frames: Vec<image::Frame>, format: Format, depth: &'static str, decoder: &'static str) -> Result<Decoded, String> {
    if frames.is_empty() {
        return Err("no frames".into());
    }
    let frames = frames
        .into_iter()
        .map(|f| {
            let (n, d) = f.delay().numer_denom_ms();
            let ms = if d == 0 { 100 } else { (n / d).max(20) };
            (f.into_buffer(), ms)
        })
        .collect();
    Ok(Decoded { frames, format, depth, decoder, own_size: None })
}

pub fn exif_date_taken(path: &Path) -> Option<String> {
    let mut decoder = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_decoder().ok()?;
    let exif = decoder.exif_metadata().ok()??;
    let raw = exif_tag_text(&exif, 0x9003)?;
    let n: Vec<u32> = raw.split([':', ' ']).filter_map(|p| p.trim().parse().ok()).collect();
    let [y, mo, d, h, mi, s] = n[..] else { return Some(raw) };
    let (h12, ap) = match h { 0 => (12, "AM"), 1..=11 => (h, "AM"), 12 => (12, "PM"), _ => (h - 12, "PM") };
    Some(format!("{mo}-{d}-{y} {h12}:{mi:02}:{s:02} {ap}"))
}

fn exif_tag_text(data: &[u8], tag: u16) -> Option<String> {
    let d = data.strip_prefix(b"Exif\0\0").unwrap_or(data);
    let le = match d.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| d.get(o..o + 2).map(|b| if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) });
    let u32_at = |o: usize| d.get(o..o + 4).map(|b| if le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) });
    let find = |ifd: usize, want: u16| -> Option<(u32, usize)> {
        let n = u16_at(ifd)? as usize;
        (0..n.min(512)).map(|i| ifd + 2 + i * 12).find(|&e| u16_at(e) == Some(want)).and_then(|e| Some((u32_at(e + 4)?, e + 8)))
    };
    let ifd0 = u32_at(4)? as usize;
    let (_, at) = find(ifd0, 0x8769)?;
    let exif_ifd = u32_at(at)? as usize;
    let (count, at) = find(exif_ifd, tag)?;
    let start = if count > 4 { u32_at(at)? as usize } else { at };
    let bytes = d.get(start..start + count as usize)?;
    let text = String::from_utf8_lossy(bytes).trim_end_matches('\0').trim().to_string();
    (!text.is_empty()).then_some(text)
}

pub fn is_pdf(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

pub fn is_djvu(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("djvu") || ext.eq_ignore_ascii_case("djv"))
}

pub fn is_fixed_page_document(path: &Path) -> bool {
    is_pdf(path) || is_djvu(path)
}

pub fn is_paged_document(path: &Path) -> bool {
    is_fixed_page_document(path) || crate::comic_archive::is_comic(path)
}

fn pdf_thumbnail(path: &Path, max_w: u32, max_h: u32) -> Result<(RgbaImage, String), String> {
    use hayro::hayro_interpret::InterpreterSettings;
    use hayro::hayro_syntax::Pdf;
    use hayro::vello_cpu::color::palette::css::WHITE;
    use hayro::{PixmapSettings, RenderCache, RenderSettings};

    let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
    let render = || {
        let document = Pdf::new(bytes).map_err(|err| format!("{err:?}"))?;
        let pages = document.pages();
        let interpreter = InterpreterSettings::default();
        let settings = RenderSettings::default();
        // Inspect enough pixels to retain fine content even in small thumbnails.
        let probe_w = max_w.clamp(512, 1024) as f32;
        let probe_h = max_h.clamp(512, 1024) as f32;
        for page in pages.iter() {
            let (w, h) = page.render_dimensions();
            if !w.is_finite() || !h.is_finite() || w < 1.0 || h < 1.0 {
                continue;
            }
            let scale = (probe_w / w).min(probe_h / h);
            let pixmap = hayro::render(
                page,
                &RenderCache::new(),
                &interpreter,
                &settings,
                &PixmapSettings {
                    x_scale: scale.max(1.0 / w),
                    y_scale: scale.max(1.0 / h),
                    bg_color: WHITE,
                },
            );
            let rgba = pixmap.data_as_u8_slice();
            if rgba.chunks_exact(4).all(|pixel| pixel[..3] == [255, 255, 255]) {
                continue;
            }
            let image = RgbaImage::from_raw(pixmap.width().into(), pixmap.height().into(), rgba.to_vec())
                .ok_or_else(|| "Invalid rendered PDF image.".to_string())?;
            let thumbnail = image::DynamicImage::ImageRgba8(image).thumbnail(max_w.max(1), max_h.max(1)).into_rgba8();
            let count = pages.len();
            let props = if count == 1 { "PDF, 1 page".to_string() } else { format!("PDF, {count} pages") };
            return Ok((thumbnail, props));
        }
        Err("The PDF has no visible pages.".into())
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(render))
        .unwrap_or_else(|_| Err("The PDF thumbnail could not be rendered.".into()))
}

pub fn decode_thumb(path: &Path, max_w: u32, max_h: u32) -> Result<(RgbaImage, String), String> {
    if is_djvu(path) {
        return std::panic::catch_unwind(|| crate::djvu::thumbnail(path, max_w, max_h))
            .unwrap_or_else(|_| Err("The DjVu thumbnail could not be rendered.".into()));
    }
    if is_pdf(path) {
        return pdf_thumbnail(path, max_w, max_h);
    }
    if crate::comic_archive::is_comic(path) {
        return std::panic::catch_unwind(|| crate::comic_archive::thumbnail(path, max_w, max_h))
            .unwrap_or_else(|_| Err("The comic thumbnail could not be rendered.".into()));
    }
    let format = Format::from_path(path).ok_or_else(|| "not an image".to_string())?;
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if format == Format::Svg {
        let d = svg(path, &bytes, Some((max_w, max_h)))?;
        let props = d.properties();
        return Ok((d.frames.into_iter().next().unwrap().0, props));
    }
    let d = decode_bytes(path, &bytes, format, false)?;
    let props = d.properties();
    let (img, _) = d.frames.into_iter().next().unwrap();
    let (w, h) = img.dimensions();
    if w <= max_w && h <= max_h {
        return Ok((img, props));
    }
    let s = (max_w as f32 / w as f32).min(max_h as f32 / h as f32);
    let tw = ((w as f32 * s).round() as u32).max(1);
    let th = ((h as f32 * s).round() as u32).max(1);
    Ok((image::imageops::thumbnail(&img, tw, th), props))
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_every_sample() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
        let mut failures = Vec::new();
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            if !super::is_image(&p) {
                continue;
            }
            match super::decode_full(&p) {
                Ok(d) => {
                    let (w, h) = d.frames[0].0.dimensions();
                    let mid = d.frames[0].0.get_pixel(w / 2, h / 2);
                    println!("{:<22} {:>10} {:<16} frames={} decoder={} centre={:?}", p.file_name().unwrap().to_string_lossy(), d.properties(), d.format.name(), d.frames.len(), d.decoder, mid.0);
                }
                Err(err) => failures.push(format!("{}: {err}", p.display())),
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }
}
