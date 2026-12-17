
use egui::TextureHandle;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const TOOLS: &[(&str, &str, u16)] = &[
    ("up", "shell32.dll", 46),
    ("view", "imageres.dll", 113),
    ("copy_to", "imageres.dll", 5304),
    ("move_to", "imageres.dll", 5303),
    ("delete", "shell32.dll", 240),
    ("rename", "shell32.dll", 242),
    ("describe", "shell32.dll", 16775),
    ("print", "imageres.dll", 76),
    ("reload", "imageres.dll", 1401),
    ("options", "shell32.dll", 16826),
    ("help", "imageres.dll", 99),
    ("browse", "imageres.dll", 5325),
    ("previous", "wmploc.dll", 29655),
    ("next", "wmploc.dll", 29654),
    ("page_previous", "shell32.dll", 16749),
    ("page_next", "shell32.dll", 16750),
    ("zoom", "shell32.dll", 23),
    ("fullscreen", "imageres.dll", 109),
    ("rotate_left", "imageres.dll", 5315),
    ("rotate_right", "imageres.dll", 5311),
    ("view_thumbnails", "shell32.dll", 63010),
    ("view_large", "shell32.dll", 63001),
    ("view_small", "shell32.dll", 62999),
    ("view_list", "shell32.dll", 51680),
    ("view_details", "shell32.dll", 63000),
];

pub const ICON_POINTS: f32 = 24.0;
pub const DIALOG_POINTS: f32 = 32.0;
const LARGE_POINTS: f32 = 32.0;

static TOOL_ICONS: OnceLock<HashMap<&'static str, TextureHandle>> = OnceLock::new();
static KIND_ICONS: OnceLock<Mutex<HashMap<(String, bool), Option<TextureHandle>>>> = OnceLock::new();

fn texture(ctx: &egui::Context, name: &str, img: image::RgbaImage) -> TextureHandle {
    let size = [img.width() as usize, img.height() as usize];
    ctx.load_texture(name, egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::NEAREST)
}

pub fn init(ctx: &egui::Context) {
    if TOOL_ICONS.get().is_some() {
        return;
    }
    let px = (ICON_POINTS * ctx.pixels_per_point()).round() as i32;
    let mut map = HashMap::new();
    for &(name, dll, id) in TOOLS {
        if let Some(img) = crate::shellns::library_icon(dll, id, px) {
            map.insert(name, texture(ctx, &format!("win:{name}"), img));
        }
    }
    let big = (DIALOG_POINTS * ctx.pixels_per_point()).round() as i32;
    for (name, id) in [("warning", 84), ("info", 81)] {
        if let Some(img) = crate::shellns::library_icon("imageres.dll", id, big) {
            map.insert(name, texture(ctx, &format!("win:{name}"), img));
        }
    }
    let _ = TOOL_ICONS.set(map);
}

pub fn icon(name: &str) -> Option<&'static TextureHandle> {
    TOOL_ICONS.get()?.get(name)
}

pub fn kind_icon(ctx: &egui::Context, dir: bool, ext: Option<&str>, points: f32) -> Option<TextureHandle> {
    let large = points >= LARGE_POINTS * 0.8;
    let key = if dir { "<folder>".to_string() } else { ext.unwrap_or("").to_ascii_lowercase() };
    let cache = KIND_ICONS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut cache = cache.lock().ok()?;
    cache
        .entry((key.clone(), large))
        .or_insert_with(|| {
            let img = crate::shellns::kind_icon((!key.is_empty()).then_some(key.as_str()), dir, large)?;
            Some(texture(ctx, &format!("kind:{key}:{large}"), img))
        })
        .clone()
}

pub fn folder_thumbnail(ctx: &egui::Context) -> Option<&'static TextureHandle> {
    static ICON: OnceLock<Option<TextureHandle>> = OnceLock::new();
    ICON.get_or_init(|| {
        let image = crate::shellns::library_icon("shell32.dll", 4, 256)?;
        let (mut left, mut top) = image.dimensions();
        let (mut right, mut bottom) = (0, 0);
        for (x, y, _) in image.enumerate_pixels().filter(|(_, _, pixel)| pixel.0[3] != 0) {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
        if right <= left || bottom <= top {
            return None;
        }
        let image = image::imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image();
        let size = [image.width() as usize, image.height() as usize];
        Some(ctx.load_texture("folder thumbnail", egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()), egui::TextureOptions::LINEAR))
    }).as_ref()
}

const FLUENT_COMIC_ICONS: &[(&str, &[u8])] = &[
    ("comic_ltr", include_bytes!("icons/fluent/text_direction_horizontal_ltr_24_regular.svg")),
    ("comic_rtl", include_bytes!("icons/fluent/text_direction_horizontal_rtl_24_regular.svg")),
    ("comic_dual", include_bytes!("icons/fluent/book_open_text_24_regular.svg")),
    ("comic_shadow", include_bytes!("icons/fluent/circle_shadow_24_regular.svg")),
    ("comic_deblock", include_bytes!("icons/fluent/blur_24_regular.svg")),
    ("comic_contrast", include_bytes!("icons/fluent/brightness_high_24_regular.svg")),
    ("comic_sharpen", include_bytes!("icons/fluent/image_sparkle_24_regular.svg")),
];

pub fn fluent_comic_icon(ctx: &egui::Context, name: &str) -> Option<&'static TextureHandle> {
    static ICONS: OnceLock<HashMap<&'static str, TextureHandle>> = OnceLock::new();
    ICONS.get_or_init(|| {
        FLUENT_COMIC_ICONS.iter().filter_map(|&(name, svg)| {
            let tree = resvg::usvg::Tree::from_data(svg, &Default::default()).ok()?;
            const SIZE: u32 = 96;
            let mut pixmap = resvg::tiny_skia::Pixmap::new(SIZE, SIZE)?;
            let scale = SIZE as f32 / tree.size().width().max(tree.size().height());
            resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
            for pixel in pixmap.data_mut().chunks_exact_mut(4) {
                let alpha = pixel[3];
                pixel[..3].fill(alpha);
            }
            let image = egui::ColorImage::from_rgba_premultiplied([SIZE as usize; 2], pixmap.data());
            Some((name, ctx.load_texture(name, image, egui::TextureOptions::LINEAR)))
        }).collect()
    }).get(name)
}
