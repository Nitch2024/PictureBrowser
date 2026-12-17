#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod avif;
mod comic_archive;
mod comic_filters;
mod decode;
mod djvu;
#[cfg(windows)]
mod default_picker;
mod files;
mod imgedit;
mod instance;
mod loader;
#[cfg(windows)]
mod registration;
mod settings;
mod settings_store;
mod shell;
mod shellns;
mod wic;

use std::path::PathBuf;

const DEFAULT_WINDOW_SIZE: [f32; 2] = [960.0, 600.0];
const MIN_WINDOW_SIZE: [f32; 2] = [480.0, 320.0];

fn main() -> eframe::Result<()> {
    /*
    // Debug helpers for the per-user UserChoiceLatest state.
    #[cfg(windows)]
    {
        if std::env::args_os().any(|a| a == "--verify-userchoice") {
            let mut out = String::new();
            for ext in [".png", ".jpg", ".dds", ".psd", ".pgm", ".qoi"] {
                match crate::registration::Association::verify(ext, "PictureBrowser.Image") {
                    Ok(ok) => out.push_str(&format!("{ext}: verify={ok}\n")),
                    Err(e) => out.push_str(&format!("{ext}: error {e:?}\n")),
                }
            }
            let _ = std::fs::write(r"C:\Users\Cedrick\Downloads\SetUserFTA_v1.8.3\verify.log", out);
            return Ok(());
        }
        if std::env::args_os().any(|a| a == "--acknowledge") {
            let mut out = String::new();
            for &(exts, _) in crate::decode::Format::EXTENSIONS {
                for e in exts.split_whitespace() {
                    let ext = format!(".{e}");
                    match crate::registration::acknowledge_handlers(&ext) {
                        Ok(n) => out.push_str(&format!("{ext}: {n}\n")),
                        Err(err) => out.push_str(&format!("{ext}: error {err:?}\n")),
                    }
                }
            }
            let _ = std::fs::write(r"C:\Users\Cedrick\Downloads\SetUserFTA_v1.8.3\ack.log", out);
            return Ok(());
        }
        if std::env::args_os().any(|a| a == "--force-userchoice") {
            let mut out = String::new();
            for &(exts, _) in crate::decode::Format::EXTENSIONS {
                for e in exts.split_whitespace() {
                    let ext = format!(".{e}");
                    let cleared = crate::registration::Association::clear(&ext);
                    let set = crate::registration::Association::set(&ext, "PictureBrowser.Image");
                    let ver = crate::registration::Association::verify(&ext, "PictureBrowser.Image");
                    out.push_str(&format!("{ext}: clear={cleared:?} set={set:?} verify={ver:?}\n"));
                }
            }
            let _ = std::fs::write(r"C:\Users\Cedrick\Downloads\SetUserFTA_v1.8.3\force.log", out);
            return Ok(());
        }
    }
    */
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

    #[cfg(windows)]
    if screenshot.is_none() && start.as_deref().is_some_and(default_picker::is_picker_file) {
        return Ok(());
    }

    if screenshot.is_none() {
        if let Some(p) = start.as_ref().filter(|p| p.is_file()) {
            if instance::hand_over(p) {
                return Ok(());
            }
        }
    }

    let mut viewport = egui::ViewportBuilder::default().with_inner_size(DEFAULT_WINDOW_SIZE).with_min_inner_size(MIN_WINDOW_SIZE).with_title("Picture Browser");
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
    let mut options = eframe::NativeOptions {
        viewport,
        #[cfg(windows)]
        renderer: eframe::Renderer::Glow,
        persist_window: screenshot.is_none(),
        ..Default::default()
    };
    // eframe writes its own file in place. Give it a private scratch file,
    // while our store saves the authoritative settings atomically.
    let scratch = tempfile::tempdir().ok();
    let mut settings_store = None;
    if let Some(scratch) = &scratch {
        let path = scratch.path().join("app.ron");
        if screenshot.is_none() {
            if let Some(directory) = eframe::storage_dir("Picture Browser") {
                settings_store = settings_store::SettingsStore::prepare(directory, &path).ok();
            }
        }
        options.persistence_path = Some(path);
    } else {
        options.persistence_path = Some(std::env::temp_dir().join(format!(
            "picture-browser-scratch-{}.ron", std::process::id()
        )));
    }
    #[cfg(target_os = "macos")]
    if screenshot.is_some() {
        options.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            b.with_activate_ignoring_other_apps(false);
        }));
    }
    let restore_maximized = std::rc::Rc::new(std::cell::Cell::new(false));
    {
        let restore_maximized = restore_maximized.clone();
        options.window_builder = Some(Box::new(move |mut viewport| {
            if viewport.inner_size.is_some_and(|size| {
                !size.x.is_finite() || !size.y.is_finite()
                    || size.x < MIN_WINDOW_SIZE[0] || size.y < MIN_WINDOW_SIZE[1]
            }) {
                viewport = viewport.with_inner_size(DEFAULT_WINDOW_SIZE).with_maximized(false).with_fullscreen(false);
                viewport.position = None;
            }
            if cfg!(windows) {
                restore_maximized.set(viewport.maximized.unwrap_or(false));
                viewport = viewport.with_maximized(false).with_fullscreen(false);
            }
            viewport
        }));
    }
    eframe::run_native("Picture Browser", options, Box::new(move |cc| {
        Ok(Box::new(app::App::new(cc, start, screenshot, restore_maximized.get(), settings_store)))
    }))
}
