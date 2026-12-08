#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod avif;
mod decode;
mod files;
mod imgedit;
mod instance;
mod loader;
mod settings;
mod shell;
mod shellns;
mod wic;

use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let mut screenshot: Option<PathBuf> = None;
    let mut start: Option<PathBuf> = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        if a == "--decode-check" {
            for f in args.by_ref() {
                let t = std::time::Instant::now();
                match decode::decode_full(std::path::Path::new(&f)) {
                    Ok(d) => println!("{}: ok {} via {} in {:.2}s", f.to_string_lossy(), d.properties(), d.decoder, t.elapsed().as_secs_f32()),
                    Err(e) => println!("{}: FAILED {e}", f.to_string_lossy()),
                }
            }
            return Ok(());
        } else if a == "--screenshot" {
            screenshot = args.next().map(PathBuf::from);
        } else if start.is_none() {
            start = Some(PathBuf::from(a));
        }
    }

    if screenshot.is_none() {
        if let Some(p) = start.as_ref().filter(|p| p.is_file()) {
            if instance::hand_over(p) {
                return Ok(());
            }
        }
    }

    let mut viewport = egui::ViewportBuilder::default().with_inner_size([960.0, 600.0]).with_min_inner_size([480.0, 320.0]).with_title("Picture Browser");
    if let Some(icon) = shellns::library_icon("shell32.dll", 51586, 64) {
        let (width, height) = icon.dimensions();
        viewport = viewport.with_icon(egui::IconData { rgba: icon.into_raw(), width, height });
    }
    if screenshot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    if screenshot.is_some() {
        options.persistence_path = Some(std::env::temp_dir().join("picture-browser-check.ron"));
    }
    #[cfg(target_os = "macos")]
    if screenshot.is_some() {
        options.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            b.with_activate_ignoring_other_apps(false);
        }));
    }
    eframe::run_native("Picture Browser", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, start, screenshot)))))
}
