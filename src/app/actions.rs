
use super::*;
use crate::shell;
use std::ffi::OsStr;

const PRINTABLE: [&str; 9] = ["jpg", "jpeg", "jpe", "png", "bmp", "dib", "gif", "tif", "tiff"];

pub(super) fn pick_image_editor(current: Option<&Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new()
        .set_title("Choose an image editor")
        .add_filter("Programs", &["exe"]);
    if let Some(directory) = current.and_then(Path::parent).filter(|path| path.is_dir()) {
        dialog = dialog.set_directory(directory);
    }
    dialog.pick_file().filter(|path| {
        path.is_file() && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    })
}

impl App {
    pub(super) fn targets(&self) -> Vec<PathBuf> {
        if self.mode == Mode::Viewer {
            self.images.get(self.current).cloned().into_iter().collect()
        } else {
            self.selected_paths()
        }
    }

    pub(super) fn target_images(&self) -> Vec<PathBuf> {
        self.targets().into_iter().filter(|p| decode::is_image(p)).collect()
    }

    pub(super) fn printable_images(&self) -> Vec<PathBuf> {
        if self.mode == Mode::Viewer {
            return self.images.get(self.current).cloned().into_iter().collect();
        }
        self.selected.iter().filter_map(|&i| self.entries.get(i)).filter(|e| e.format.is_some()).map(|e| e.path.clone()).collect()
    }

    fn here(&self) -> PathBuf {
        if self.mode == Mode::Viewer {
            if let Some(dir) = self.images.get(self.current).and_then(|p| p.parent()) {
                return dir.to_path_buf();
            }
        }
        self.folder.clone()
    }


    pub(super) fn print_images(&mut self) {
        let errors: Vec<String> = self.printable_images().iter().filter_map(|p| print_one(p).err().map(|e| format!("{}: {e}", files::display_name(p)))).collect();
        if !errors.is_empty() {
            self.dialog = Dialog::Message(format!("Some images could not be printed:\n{}", errors.join("\n")));
        }
    }

    pub(super) fn print_setup(&mut self) {
        if let Err(e) = shell::verb(OsStr::new("ms-settings:printers"), "open") {
            self.dialog = Dialog::Message(format!("Could not open the printer settings: {e}"));
        }
    }


    pub(super) fn clip_files(&mut self, cut: bool) {
        let paths = self.targets();
        if paths.is_empty() {
            return;
        }
        if let Err(e) = shell::set_clipboard_files(&paths, cut) {
            self.dialog = Dialog::Message(e);
        }
    }

    pub(super) fn paste_files(&mut self) {
        let Some((paths, cut)) = shell::clipboard_files() else {
            self.dialog = Dialog::Message("There are no files on the clipboard to paste.".into());
            return;
        };
        let dest = self.here();
        let (done, errors) = files::transfer(&paths, &dest, cut, self.settings.duplicates, self.settings.skip_identical);
        self.after_transfer(&paths, done, errors, cut);
    }

    pub(super) fn copy_move_to(&mut self, move_them: bool) {
        let paths = self.targets();
        if paths.is_empty() {
            self.dialog = Dialog::Message("You must make a selection".into());
            return;
        }
        let title = if move_them { "Move to folder" } else { "Copy to folder" };
        let Some(dest) = rfd::FileDialog::new().set_title(title).set_directory(self.here()).pick_folder() else { return };
        let (done, errors) = files::transfer(&paths, &dest, move_them, self.settings.duplicates, self.settings.skip_identical);
        self.after_transfer(&paths, done, errors, move_them);
    }

    fn after_transfer(&mut self, sources: &[PathBuf], done: Vec<PathBuf>, errors: Vec<String>, moved: bool) {
        if moved {
            let gone: Vec<PathBuf> = sources.iter().filter(|p| !p.exists()).cloned().collect();
            self.forget_images(&gone);
            if self.mode == Mode::Viewer && !gone.is_empty() && self.settings.exit_after_delete {
                self.back_to_browser();
            }
        }
        self.shell_kids.clear();
        let focus = done.iter().find(|p| p.parent() == Some(self.folder.as_path())).cloned().or_else(|| self.focused_path());
        self.reload_listing(focus);
        if !errors.is_empty() {
            self.dialog = Dialog::Message(format!("Some files could not be {}:\n{}", if moved { "moved" } else { "copied" }, errors.join("\n")));
        }
    }

    fn forget_images(&mut self, gone: &[PathBuf]) {
        if gone.is_empty() || self.images.is_empty() {
            return;
        }
        self.images.retain(|p| !gone.contains(p));
        self.cache.retain(|p, _| !gone.contains(p));
        if self.images.is_empty() {
            if self.mode == Mode::Viewer {
                self.back_to_browser();
            }
        } else if self.mode == Mode::Viewer {
            self.current = self.current.min(self.images.len() - 1);
            self.show_current();
        }
    }


    pub(super) fn new_folder(&mut self) {
        let path = files::unique_in(&self.folder, OsStr::new("New Folder"));
        match std::fs::create_dir(&path) {
            Ok(()) => {
                self.shell_kids.clear();
                self.reload_listing(Some(path.clone()));
                self.start_rename(path);
            }
            Err(e) => self.dialog = Dialog::Message(format!("Could not create the folder: {e}")),
        }
    }

    pub(super) fn open_describe(&mut self) {
        let paths = self.targets();
        let Some(first) = paths.first() else { return };
        let text = if paths.len() == 1 {
            let name = files::display_name(first).to_lowercase();
            first.parent().map(files::read_descriptions).and_then(|d| d.get(&name).cloned()).unwrap_or_default()
        } else {
            String::new()
        };
        self.dialog = Dialog::Describe { paths, text };
    }

    pub(super) fn save_description(&mut self, paths: &[PathBuf], text: &str) {
        let mut by_dir: HashMap<PathBuf, Vec<String>> = HashMap::new();
        for p in paths {
            if let Some(dir) = p.parent() {
                by_dir.entry(dir.to_path_buf()).or_default().push(files::display_name(p));
            }
        }
        for (dir, names) in by_dir {
            if let Err(e) = files::write_descriptions(&dir, &names, text, self.settings.descript_hidden) {
                self.dialog = Dialog::Message(e);
            }
        }
        let keep = self.focused_path();
        self.reload_listing(keep);
    }


    pub(super) fn copy_image_of(&mut self, ctx: &egui::Context, path: &Path) {
        match decode::decode_full(path) {
            Ok(d) => {
                if let Some((img, _)) = d.frames.first() {
                    ctx.copy_image(to_color_image(img));
                }
            }
            Err(e) => self.dialog = Dialog::Message(format!("Could not copy the image: {e}")),
        }
    }

    pub(super) fn open_in_editor(&mut self, image: &Path) {
        let editor = match self.settings.external_editor.take().filter(|path| path.is_file()) {
            Some(editor) => editor,
            None => {
                let Some(editor) = pick_image_editor(None) else {
                    return;
                };
                editor
            }
        };

        match std::process::Command::new(&editor).arg(image).spawn() {
            Ok(_) => self.settings.external_editor = Some(editor),
            Err(error) => {
                self.dialog = Dialog::Message(format!("Could not start {}. {error}", editor.display()));
            }
        }
    }

    pub(super) fn open_file_dialog(&mut self) {
        let exts = ["avif", "webp", "jxl", "heic", "heif", "svg", "svgz", "jpg", "jpeg", "png", "gif", "bmp", "tif", "tiff", "tga", "ico", "psd", "pcx", "qoi", "dds", "hdr", "pdf", "cbz", "cbr"];
        let Some(file) = rfd::FileDialog::new().set_title("Open").set_directory(self.here()).add_filter("Images, PDFs, and comics", &exts).add_filter("All files", &["*"]).pick_file() else { return };
        if let Some(dir) = file.parent() {
            self.open_folder(dir.to_path_buf());
        }
        if let Some(&i) = self.index_of.get(&file) {
            self.set_focus(i, false, false);
        }
        self.open_viewer_at(&file);
    }

    pub(super) fn close_all_viewers(&mut self) {
        if self.leaving_edit(super::edit::Leave::CloseAll) {
            return;
        }
        self.back_to_browser();
        self.cache.clear();
        self.images.clear();
    }


    pub(super) fn page_count(&self) -> usize {
        self.current_image().map(|i| i.frames.len()).unwrap_or(0)
    }

    pub(super) fn go_page(&mut self, to: isize) {
        let n = self.page_count() as isize;
        if n > 1 {
            self.frame = to.rem_euclid(n) as usize;
            self.frame_since = Instant::now();
        }
    }


    pub(super) fn quick_refresh(&mut self) {
        let focus = self.focused_path();
        let mut chosen: Vec<PathBuf> = self.selected.iter().map(|&i| self.entries[i].path.clone()).collect();
        let props: HashMap<PathBuf, String> = self.entries.iter().map(|e| (e.path.clone(), e.props.clone())).collect();
        self.entries = files::list(&self.folder, self.settings.show_hidden, self.settings.images_only).unwrap_or_default();
        for e in &mut self.entries {
            if let Some(p) = props.get(&e.path) {
                e.props = p.clone();
            }
        }
        if self.settings.auto_select_new {
            let fresh: Vec<PathBuf> = self.entries.iter().filter(|e| !props.contains_key(&e.path)).map(|e| e.path.clone()).collect();
            if !fresh.is_empty() {
                chosen = fresh;
            }
        }
        self.selected.clear();
        self.focus = None;
        self.resort();
        self.selected = chosen.iter().filter_map(|p| self.index_of.get(p).copied()).collect();
        self.focus = focus.and_then(|p| self.index_of.get(&p).copied());
        self.folder_stamp = std::fs::metadata(&self.folder).and_then(|m| m.modified()).ok();
    }

    pub(super) fn rebuild_thumbnails(&mut self) {
        self.loader.new_generation();
        let paths: Vec<PathBuf> = self.entries.iter().map(|e| e.path.clone()).collect();
        for p in &paths {
            self.thumbs.remove(p);
            self.previews.remove(p);
            self.cache.remove(p);
            self.errors.remove(p);
        }
        self.thumbs.retain(|_, s| !matches!(s, Slot::Pending));
        self.previews.retain(|_, s| !matches!(s, Slot::Pending));
        for e in &mut self.entries {
            e.props.clear();
        }
        self.preview_wanted = self.focused_path().map(|p| (p, Instant::now()));
    }

    pub(super) fn poll_folder(&mut self, ctx: &egui::Context) {
        if !self.settings.auto_refresh {
            return;
        }
        let every = std::time::Duration::from_millis(1500);
        if self.last_poll.elapsed() >= every {
            self.last_poll = Instant::now();
            let stamp = std::fs::metadata(&self.folder).and_then(|m| m.modified()).ok();
            if self.folder_stamp.is_none() {
                self.folder_stamp = stamp;
            } else if stamp != self.folder_stamp {
                if self.settings.refresh_kind == 1 {
                    let keep = self.focused_path();
                    self.reload_listing(keep);
                    self.folder_stamp = stamp;
                } else {
                    self.quick_refresh();
                }
            }
        }
        ctx.request_repaint_after(every);
    }
}

fn print_one(path: &Path) -> Result<(), String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if PRINTABLE.contains(&ext.as_str()) {
        return shell::verb(path.as_os_str(), "print");
    }
    let d = decode::decode_full(path)?;
    let (img, _) = d.frames.into_iter().next().ok_or("no picture")?;
    let dir = std::env::temp_dir().join("picture-browser-print");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
    let out = dir.join(format!("{stem}.png"));
    img.save(&out).map_err(|e| e.to_string())?;
    shell::verb(out.as_os_str(), "print")
}
