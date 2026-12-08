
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
