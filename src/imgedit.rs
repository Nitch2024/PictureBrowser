
use image::RgbaImage;
use std::path::Path;

pub const FILTERS: [&str; 4] = ["Nearest", "Bilinear", "Bicubic", "Lanczos"];

fn filter_type(k: u8) -> image::imageops::FilterType {
    use image::imageops::FilterType::*;
    match k {
        0 => Nearest,
        1 => Triangle,
        2 => CatmullRom,
        _ => Lanczos3,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ResizeSpec {
    pub percent: bool,
    pub w: f32,
    pub h: f32,
    pub keep_ratio: bool,
    pub filter: u8,
}

impl Default for ResizeSpec {
    fn default() -> Self {
        ResizeSpec { percent: true, w: 50.0, h: 50.0, keep_ratio: true, filter: 3 }
    }
}

impl ResizeSpec {
    pub fn size_for(&self, w: u32, h: u32) -> (u32, u32) {
        let (w, h) = (w as f32, h as f32);
        let (mut nw, mut nh) = if self.percent { (w * self.w / 100.0, h * self.h / 100.0) } else { (self.w, self.h) };
        if self.keep_ratio {
            let s = if self.percent { self.w / 100.0 } else { (nw / w).min(nh / h) };
            nw = w * s;
            nh = h * s;
        }
        ((nw.round() as u32).clamp(1, 32768), (nh.round() as u32).clamp(1, 32768))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Adjust {
    pub brightness: i32,
    pub contrast: i32,
    pub gamma: f32,
    pub saturation: i32,
}

impl Default for Adjust {
    fn default() -> Self {
        Adjust { brightness: 0, contrast: 0, gamma: 1.0, saturation: 0 }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    RotateLeft,
    RotateRight,
    Rotate180,
    FlipHorizontal,
    FlipVertical,
    Crop { x: u32, y: u32, w: u32, h: u32 },
    Resize(ResizeSpec),
    Adjust(Adjust),
}

impl Action {
    pub fn name(&self) -> &'static str {
        match self {
            Action::RotateLeft => "Rotate 90° left",
            Action::RotateRight => "Rotate 90° right",
            Action::Rotate180 => "Rotate 180°",
            Action::FlipHorizontal => "Flip horizontal",
            Action::FlipVertical => "Flip vertical",
            Action::Crop { .. } => "Crop",
            Action::Resize(_) => "Resize",
            Action::Adjust(_) => "Adjust",
        }
    }

    pub fn apply(&self, img: &RgbaImage, scale: f32) -> RgbaImage {
        use image::imageops;
        match self {
            Action::RotateLeft => imageops::rotate270(img),
            Action::RotateRight => imageops::rotate90(img),
            Action::Rotate180 => imageops::rotate180(img),
            Action::FlipHorizontal => imageops::flip_horizontal(img),
            Action::FlipVertical => imageops::flip_vertical(img),
            Action::Crop { x, y, w, h } => {
                let s = |v: u32| (v as f32 * scale).round() as u32;
                let (iw, ih) = img.dimensions();
                let x = s(*x).min(iw.saturating_sub(1));
                let y = s(*y).min(ih.saturating_sub(1));
                let w = s(*w).max(1).min(iw - x);
                let h = s(*h).max(1).min(ih - y);
                imageops::crop_imm(img, x, y, w, h).to_image()
            }
            Action::Resize(spec) => {
                let mut spec = *spec;
                if !spec.percent {
                    spec.w *= scale;
                    spec.h *= scale;
                }
                let (w, h) = spec.size_for(img.width(), img.height());
                imageops::resize(img, w, h, filter_type(spec.filter))
            }
            Action::Adjust(a) => adjust(img, a),
        }
    }
}

pub fn adjust(img: &RgbaImage, a: &Adjust) -> RgbaImage {
    let b = a.brightness as f32 / 100.0;
    let c = 1.0 + a.contrast as f32 / 100.0;
    let c = if c > 1.0 { 1.0 + (c - 1.0) * 3.0 } else { c };
    let g = 1.0 / a.gamma.clamp(0.05, 10.0);
    let lut: Vec<u8> = (0..256)
        .map(|v| {
            let x = ((v as f32 / 255.0 - 0.5) * c + 0.5 + b).clamp(0.0, 1.0);
            (x.powf(g) * 255.0).round().clamp(0.0, 255.0) as u8
        })
        .collect();
    let sat = 1.0 + a.saturation as f32 / 100.0;
    let mut out = img.clone();
    for p in out.pixels_mut() {
        let (r, gr, bl) = (lut[p[0] as usize] as f32, lut[p[1] as usize] as f32, lut[p[2] as usize] as f32);
        if a.saturation == 0 {
            p[0] = r as u8;
            p[1] = gr as u8;
            p[2] = bl as u8;
        } else {
            let l = 0.299 * r + 0.587 * gr + 0.114 * bl;
            p[0] = (l + (r - l) * sat).round().clamp(0.0, 255.0) as u8;
            p[1] = (l + (gr - l) * sat).round().clamp(0.0, 255.0) as u8;
            p[2] = (l + (bl - l) * sat).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SaveFormat {
    Jpeg,
    Png,
    Webp,
    Bmp,
    Tiff,
    Targa,
    Gif,
}

impl SaveFormat {
    pub const ALL: [Self; 7] = [Self::Jpeg, Self::Png, Self::Webp, Self::Bmp, Self::Tiff, Self::Targa, Self::Gif];

    pub fn label(self) -> &'static str {
        match self {
            Self::Jpeg => "JPEG",
            Self::Png => "PNG",
            Self::Webp => "WebP (lossless)",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
            Self::Targa => "Targa",
            Self::Gif => "GIF",
        }
    }

    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Jpeg => &["jpg", "jpeg", "jpe", "jfif"],
            Self::Png => &["png"],
            Self::Webp => &["webp"],
            Self::Bmp => &["bmp"],
            Self::Tiff => &["tif", "tiff"],
            Self::Targa => &["tga"],
            Self::Gif => &["gif"],
        }
    }

    pub fn matches_path(self, path: &Path) -> bool {
        path.extension().is_some_and(|ext| self.extensions().iter().any(|candidate| ext.eq_ignore_ascii_case(candidate)))
    }
}

pub fn can_write(path: &Path) -> bool {
    SaveFormat::ALL.into_iter().any(|format| format.matches_path(path))
}

pub fn save(frames: &[(RgbaImage, u32)], path: &Path, quality: u8) -> Result<(), String> {
    let (first, _) = frames.first().ok_or("no picture")?;
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let tmp = path.with_extension(format!("{ext}.saving"));
    let result = (|| -> Result<(), String> {
        let file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut w = std::io::BufWriter::new(file);
        let r = match ext.as_str() {
            "jpg" | "jpeg" | "jpe" | "jfif" => image::DynamicImage::ImageRgba8(first.clone()).to_rgb8().write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, quality)),
            "png" => first.write_to(&mut w, image::ImageFormat::Png),
            "bmp" => first.write_to(&mut w, image::ImageFormat::Bmp),
            "tif" | "tiff" => first.write_to(&mut w, image::ImageFormat::Tiff),
            "tga" => first.write_to(&mut w, image::ImageFormat::Tga),
            "webp" => first.write_with_encoder(image::codecs::webp::WebPEncoder::new_lossless(&mut w)),
            "gif" => {
                let mut enc = image::codecs::gif::GifEncoder::new_with_speed(&mut w, 10);
                if frames.len() > 1 {
                    let _ = enc.set_repeat(image::codecs::gif::Repeat::Infinite);
                }
                let fs = frames.iter().map(|(img, ms)| image::Frame::from_parts(img.clone(), 0, 0, image::Delay::from_numer_denom_ms(*ms.max(&20), 1)));
                enc.encode_frames(fs)
            }
            other => return Err(format!("Saving as .{other} isn't supported; save as JPEG, PNG, BMP, TIFF, Targa, WebP or GIF.")),
        };
        r.map_err(|e| e.to_string())?;
        use std::io::Write;
        w.flush().map_err(|e| e.to_string())
    })();
    match result {
        Ok(()) => std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            e.to_string()
        }),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_change_size_and_pixels_as_expected() {
        let mut img = RgbaImage::new(40, 20);
        img.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        let r = Action::RotateRight.apply(&img, 1.0);
        assert_eq!(r.dimensions(), (20, 40));
        assert_eq!(r.get_pixel(19, 0)[0], 255, "top-left goes to top-right when turned right");
        let l = Action::RotateLeft.apply(&img, 1.0);
        assert_eq!(l.get_pixel(0, 39)[0], 255, "top-left goes to bottom-left when turned left");
        assert_eq!(Action::FlipHorizontal.apply(&img, 1.0).get_pixel(39, 0)[0], 255);
        assert_eq!(Action::FlipVertical.apply(&img, 1.0).get_pixel(0, 19)[0], 255);
        assert_eq!(Action::Crop { x: 10, y: 5, w: 15, h: 8 }.apply(&img, 1.0).dimensions(), (15, 8));
        let spec = ResizeSpec { percent: false, w: 100.0, h: 100.0, keep_ratio: true, filter: 3 };
        assert_eq!(Action::Resize(spec).apply(&img, 1.0).dimensions(), (100, 50));
        let half = ResizeSpec { percent: true, w: 50.0, h: 50.0, keep_ratio: true, filter: 1 };
        assert_eq!(Action::Resize(half).apply(&img, 1.0).dimensions(), (20, 10));
        let bright = adjust(&img, &Adjust { brightness: 50, ..Default::default() });
        assert!(bright.get_pixel(5, 5)[0] > img.get_pixel(5, 5)[0]);
    }

    #[test]
    fn saves_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("pb-imgedit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = RgbaImage::from_pixel(30, 10, image::Rgba([10, 200, 30, 255]));
        for ext in ["png", "jpg", "bmp", "tif", "tga", "webp", "gif"] {
            let p = dir.join(format!("t.{ext}"));
            save(&[(img.clone(), 100)], &p, 90).unwrap_or_else(|e| panic!("{ext}: {e}"));
            let back = image::open(&p).unwrap_or_else(|e| panic!("{ext}: {e}"));
            assert_eq!((back.width(), back.height()), (30, 10), "{ext}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
