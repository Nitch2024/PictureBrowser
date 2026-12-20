
use crate::files::SortBy;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum ViewMode {
    Thumbnails,
    LargeIcons,
    SmallIcons,
    List,
    Details,
}

impl ViewMode {
    pub const ALL: [(ViewMode, &'static str, &'static str); 5] = [
        (ViewMode::Thumbnails, "Thumbnails", "F8"),
        (ViewMode::LargeIcons, "Large icons", "F9"),
        (ViewMode::SmallIcons, "Small icons", "F10"),
        (ViewMode::List, "List", "F11"),
        (ViewMode::Details, "Details", "F12"),
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum PreviewPos {
    Left,
    Middle,
    Right,
}

pub const COLUMN_NAMES: [&str; 6] = ["Name", "Size", "Type", "Modified", "Image Properties", "Description"];

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub last_folder: Option<PathBuf>,
    pub external_editor: Option<PathBuf>,
    pub quick_save_formats: Vec<crate::imgedit::SaveFormat>,
    pub remember_dir: bool,
    pub view: ViewMode,
    pub sort_by: SortBy,
    pub sort_reverse: bool,
    pub show_hidden: bool,
    pub images_only: bool,
    pub show_toolbar: bool,
    pub show_status: bool,
    pub show_pathbox: bool,
    pub show_tree: bool,
    pub show_preview: bool,
    pub viewer_toolbar: bool,
    pub pdf_show_gaps: bool,
    pub djvu_thicken_text: bool,
    pub pdf_load_neighbors: bool,
    pub comic_load_neighbors: bool,
    pub pdf_filter_out: bool,
    pub comic_filter_out: bool,
    pub pdf_double_page: bool,
    pub pdf_continuous: bool,
    pub comic: crate::comic_filters::ComicOptions,
    pub comic_reading_directions: BTreeMap<PathBuf, bool>,
    pub viewer_status: bool,
    pub tree_width: f32,
    pub preview_height: f32,
    pub thumb_w: u32,
    pub thumb_h: u32,
    pub thumb_border: u32,
    pub auto_shrink: bool,
    pub auto_zoom: bool,
    pub confirm_delete: bool,
    pub columns_shown: [bool; 6],
    pub column_widths: [f32; 6],
    pub preview_pos: PreviewPos,
    pub preview_width: f32,
    pub show_shortcuts: bool,

    pub show_menu: bool,
    pub hide_preview_in_thumbs: bool,
    pub window_save: u8,
    pub title_path: bool,
    pub show_drives: bool,
    pub system_icons: bool,
    pub column_autowidth: bool,
    pub gridlines: bool,
    pub full_row_select: bool,
    pub hilite_mode: u8,
    pub thumb_folders: bool,
    pub thumb_non_images: bool,
    pub viewer_menu: bool,
    pub full_path: bool,
    pub always_on_top: bool,
    pub start_full_screen: bool,
    pub hide_cursor_full: bool,
    pub auto_size_window: bool,
    pub center_window: bool,
    pub snap_cursor: bool,
    pub reset_zoom: bool,
    pub view_all_in_folder: bool,
    pub exit_after_delete: bool,
    pub no_recycle: bool,
    pub duplicates: u8,
    pub skip_identical: bool,
    pub descript_hidden: bool,
    pub descript_oem: bool,
    pub startup_files: u8,
    pub dropped_files: u8,
    pub ddb: bool,
    pub no_gif_animation: bool,
    pub print_setup_first: bool,
    pub tooltips: bool,
    pub infotips: bool,
    #[serde(default)]
    pub xn_template: bool,

    pub thumb_shadow: bool,
    pub thumb_border_color: [u8; 3],
    pub thumb_margin: u32,
    pub cell_bg_on: bool,
    pub cell_bg: [u8; 3],
    pub cell_border_on: bool,
    pub cell_border: [u8; 3],
    pub cell_spacing: u32,
    pub label_spacing: bool,
    pub image_align: u8,
    pub label_align: u8,
    pub label_font: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            last_folder: None,
            external_editor: None,
            quick_save_formats: crate::imgedit::SaveFormat::ALL.to_vec(),
            remember_dir: true,
            view: ViewMode::List,
            sort_by: SortBy::Name,
            sort_reverse: false,
            show_hidden: false,
            images_only: false,
            show_toolbar: true,
            show_status: true,
            show_pathbox: true,
            show_tree: true,
            show_preview: true,
            viewer_toolbar: true,
            pdf_show_gaps: true,
            djvu_thicken_text: false,
            pdf_load_neighbors: false,
            comic_load_neighbors: false,
            pdf_filter_out: false,
            comic_filter_out: false,
            pdf_double_page: false,
            pdf_continuous: false,
            comic: Default::default(),
            comic_reading_directions: BTreeMap::new(),
            viewer_status: true,
            tree_width: 200.0,
            preview_height: 200.0,
            thumb_w: 128,
            thumb_h: 96,
            thumb_border: 3,
            auto_shrink: false,
            auto_zoom: false,
            confirm_delete: true,
            columns_shown: [true, true, false, false, true, true],
            column_widths: [100.0, 85.0, 95.0, 125.0, 120.0, 275.0],
            preview_pos: PreviewPos::Left,
            preview_width: 260.0,
            show_shortcuts: false,
            show_menu: true,
            hide_preview_in_thumbs: false,
            window_save: 0,
            title_path: true,
            show_drives: false,
            system_icons: false,
            column_autowidth: false,
            gridlines: true,
            full_row_select: true,
            hilite_mode: 2,
            thumb_folders: true,
            thumb_non_images: false,
            viewer_menu: true,
            full_path: false,
            always_on_top: false,
            start_full_screen: false,
            hide_cursor_full: true,
            auto_size_window: true,
            center_window: true,
            snap_cursor: false,
            reset_zoom: true,
            view_all_in_folder: true,
            exit_after_delete: false,
            no_recycle: false,
            duplicates: 0,
            skip_identical: false,
            descript_hidden: true,
            descript_oem: false,
            startup_files: 0,
            dropped_files: 0,
            ddb: false,
            no_gif_animation: false,
            print_setup_first: false,
            tooltips: true,
            infotips: true,
            xn_template: true,
            thumb_shadow: true,
            thumb_border_color: [255, 255, 255],
            thumb_margin: 10,
            cell_bg_on: true,
            cell_bg: [234, 234, 234],
            cell_border_on: true,
            cell_border: [172, 172, 172],
            cell_spacing: 0,
            label_spacing: false,
            image_align: 1,
            label_align: 1,
            label_font: "Segoe UI".into(),
        }
    }
}

impl Settings {
    pub fn comic_options(&self, path: &Path) -> crate::comic_filters::ComicOptions {
        crate::comic_filters::ComicOptions {
            right_to_left: self.comic_reading_directions.get(path).copied()
                .unwrap_or(self.comic.right_to_left),
            ..self.comic
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comic_reading_direction_is_saved_independently_for_each_archive() {
        let mut settings = Settings::default();
        let manga = PathBuf::from("manga.cbz");
        let comic = PathBuf::from("comic.cbr");
        settings.comic_reading_directions.insert(manga.clone(), true);
        settings.comic_reading_directions.insert(comic.clone(), false);
        let restored: Settings = ron::from_str(&ron::to_string(&settings).unwrap()).unwrap();
        assert!(restored.comic_options(&manga).right_to_left);
        assert!(!restored.comic_options(&comic).right_to_left);
        assert!(!restored.comic_options(Path::new("unseen.cbz")).right_to_left);
    }
}
