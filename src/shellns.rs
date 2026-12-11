
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct ShellItem {
    pub key: String,
    pub name: String,
    pub path: Option<PathBuf>,
    pub pidl: Vec<u8>,
    pub has_children: bool,
    pub icon: Option<image::RgbaImage>,
}

pub const THIS_PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";

pub fn desktop_pidl() -> Vec<u8> {
    vec![0, 0]
}

#[cfg(windows)]
pub fn children(parent: &[u8], hidden: bool) -> Vec<ShellItem> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
    use windows::Win32::UI::Shell::*;

    const SFGAO_HASSUBFOLDER: u32 = 0x8000_0000;
    const SFGAO_FILESYSTEM: u32 = 0x4000_0000;
    const SFGAO_FOLDER: u32 = 0x2000_0000;
    const SFGAO_STREAM: u32 = 0x0040_0000;
    const SFGAO_FILESYSANCESTOR: u32 = 0x1000_0000;

    let mut out = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(desktop) = SHGetDesktopFolder() else { return out };
        let parent_ptr = parent.as_ptr() as *const ITEMIDLIST;
        let folder: IShellFolder = if parent.len() <= 2 {
            desktop.clone()
        } else {
            match desktop.BindToObject(parent_ptr, None::<&IBindCtx>) {
                Ok(f) => f,
                Err(_) => return out,
            }
        };
        let flags = SHCONTF_FOLDERS.0 as u32 | if hidden { SHCONTF_INCLUDEHIDDEN.0 as u32 } else { 0 };
        let mut list: Option<IEnumIDList> = None;
        let hr = folder.EnumObjects(HWND::default(), flags, &mut list);
        let Some(list) = list.filter(|_| hr.is_ok()) else { return out };
        let mut items: Vec<*mut ITEMIDLIST> = Vec::new();
        loop {
            let mut one = [std::ptr::null_mut(); 1];
            let mut got = 0u32;
            if list.Next(&mut one, Some(&mut got)).0 != 0 || got == 0 {
                break;
            }
            items.push(one[0]);
        }
        if parent.len() > 2 {
            items.sort_by(|a, b| {
                let hr = folder.CompareIDs(LPARAM(0), *a, *b);
                ((hr.0 & 0xFFFF) as i16).cmp(&0)
            });
        }
        let name_of = |rel: *const ITEMIDLIST, how: SHGDNF| -> Option<String> {
            let mut sr = STRRET::default();
            folder.GetDisplayNameOf(rel, how, &mut sr).ok()?;
            let mut p = PWSTR::null();
            StrRetToStrW(&mut sr, Some(rel), &mut p).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        };
        for rel in items {
            let relc = rel as *const ITEMIDLIST;
            let mut attrs: u32 = SFGAO_HASSUBFOLDER | SFGAO_FILESYSTEM | SFGAO_FOLDER | SFGAO_STREAM | SFGAO_FILESYSANCESTOR;
            let _ = folder.GetAttributesOf(&[relc], &mut attrs);
            let holds_files = attrs & (SFGAO_FILESYSTEM | SFGAO_FILESYSANCESTOR) != 0;
            if attrs & SFGAO_FOLDER != 0 && attrs & SFGAO_STREAM == 0 && holds_files {
                let name = name_of(relc, SHGDN_NORMAL).unwrap_or_default();
                let key = name_of(relc, SHGDN_FORPARSING).unwrap_or_else(|| name.clone());
                let abs = ILCombine(Some(parent_ptr), Some(relc));
                if !abs.is_null() {
                    let size = ILGetSize(Some(abs)) as usize;
                    let pidl = std::slice::from_raw_parts(abs as *const u8, size).to_vec();
                    let mut buf = [0u16; 260];
                    let path = if attrs & SFGAO_FILESYSTEM != 0 && SHGetPathFromIDListW(abs, &mut buf).as_bool() {
                        let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
                        Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
                    } else {
                        None
                    };
                    let icon = pidl_icon(abs);
                    ILFree(Some(abs));
                    out.push(ShellItem { key, name, path, pidl, has_children: attrs & SFGAO_HASSUBFOLDER != 0, icon });
                }
            }
            ILFree(Some(relc));
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|item| {
        let key = item.key.to_lowercase();
        let path = item.path.as_ref().map(|p| p.to_string_lossy().to_lowercase());
        let new = !seen.contains(&key) && path.as_ref().is_none_or(|p| !seen.contains(p));
        seen.insert(key);
        if let Some(p) = path {
            seen.insert(p);
        }
        new
    });
    out
}

#[cfg(windows)]
unsafe fn pidl_icon(pidl: *const windows::Win32::UI::Shell::Common::ITEMIDLIST) -> Option<image::RgbaImage> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Shell::*;
    let mut info = SHFILEINFOW::default();
    let ok = SHGetFileInfoW(PCWSTR(pidl as *const u16), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut info), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_PIDL | SHGFI_ICON | SHGFI_SMALLICON);
    if ok == 0 || info.hIcon.is_invalid() {
        return None;
    }
    icon_pixels(info.hIcon)
}

#[cfg(windows)]
pub fn path_icon(path: &Path) -> Option<image::RgbaImage> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Shell::*;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        let mut info = SHFILEINFOW::default();
        let ok = SHGetFileInfoW(PCWSTR(wide.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut info), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_SMALLICON);
        if ok == 0 || info.hIcon.is_invalid() {
            return None;
        }
        icon_pixels(info.hIcon)
    }
}

#[cfg(windows)]
pub fn library_icon(dll: &str, id: u16, px: i32) -> Option<image::RgbaImage> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{FreeLibrary, HANDLE, HINSTANCE};
    use windows::Win32::System::LibraryLoader::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let wide: Vec<u16> = dll.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let module = LoadLibraryExW(PCWSTR(wide.as_ptr()), HANDLE::default(), LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE | LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let icon = LoadImageW(HINSTANCE(module.0), PCWSTR(id as usize as *const u16), IMAGE_ICON, px, px, LR_DEFAULTCOLOR).ok();
        let img = icon.and_then(|h| icon_pixels(HICON(h.0)));
        let _ = FreeLibrary(module);
        img
    }
}

#[cfg(not(windows))]
pub fn library_icon(_dll: &str, _id: u16, _px: i32) -> Option<image::RgbaImage> {
    None
}

#[cfg(windows)]
pub fn set_window_icons(hwnd: isize, dll: &str, id: u16) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, WPARAM};
    use windows::Win32::System::LibraryLoader::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let wide: Vec<u16> = dll.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let Ok(module) = LoadLibraryExW(PCWSTR(wide.as_ptr()), HANDLE::default(), LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE | LOAD_LIBRARY_SEARCH_SYSTEM32) else { return false };
        let load = |size: i32| LoadImageW(HINSTANCE(module.0), PCWSTR(id as usize as *const u16), IMAGE_ICON, size, size, LR_DEFAULTCOLOR).ok();
        let big = load(GetSystemMetrics(SM_CXICON).max(32) * 2);
        let small = load(GetSystemMetrics(SM_CXSMICON).max(16) * 2);
        let window = HWND(hwnd as *mut _);
        for (which, icon) in [(ICON_BIG, big), (ICON_SMALL, small)] {
            if let Some(h) = icon {
                SendMessageW(window, WM_SETICON, WPARAM(which as usize), LPARAM(h.0 as isize));
            }
        }
        big.is_some()
    }
}

#[cfg(not(windows))]
pub fn set_window_icons(_hwnd: isize, _dll: &str, _id: u16) -> bool {
    false
}

#[cfg(windows)]
pub fn kind_icon(ext: Option<&str>, dir: bool, large: bool) -> Option<image::RgbaImage> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
    use windows::Win32::UI::Shell::*;
    let name = if dir { "folder".to_string() } else { format!("file.{}", ext.unwrap_or("")) };
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let attrs = if dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    let size = if large { SHGFI_LARGEICON } else { SHGFI_SMALLICON };
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        let mut info = SHFILEINFOW::default();
        let ok = SHGetFileInfoW(PCWSTR(wide.as_ptr()), attrs, Some(&mut info), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_USEFILEATTRIBUTES | SHGFI_ICON | size);
        if ok == 0 || info.hIcon.is_invalid() {
            return None;
        }
        icon_pixels(info.hIcon)
    }
}

#[cfg(not(windows))]
pub fn kind_icon(_ext: Option<&str>, _dir: bool, _large: bool) -> Option<image::RgbaImage> {
    None
}

#[cfg(windows)]
pub(crate) unsafe fn icon_pixels(icon: windows::Win32::UI::WindowsAndMessaging::HICON) -> Option<image::RgbaImage> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut ii = ICONINFO::default();
    let result = (|| {
        GetIconInfo(icon, &mut ii).ok()?;
        let mut bm = BITMAP::default();
        if GetObjectW(HGDIOBJ(ii.hbmColor.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if w <= 0 || h <= 0 {
            return None;
        }
        let dc = GetDC(HWND::default());
        let read = |bmp: HBITMAP| -> Vec<u8> {
            let mut bi = BITMAPINFO::default();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = w;
            bi.bmiHeader.biHeight = -h;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let mut buf = vec![0u8; (w * h * 4) as usize];
            GetDIBits(dc, bmp, 0, h as u32, Some(buf.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
            buf
        };
        let mut px = read(ii.hbmColor);
        if px.chunks(4).all(|p| p[3] == 0) {
            let mask = read(ii.hbmMask);
            for (p, m) in px.chunks_mut(4).zip(mask.chunks(4)) {
                p[3] = if m[0] == 0 { 255 } else { 0 };
            }
        }
        ReleaseDC(HWND::default(), dc);
        for p in px.chunks_mut(4) {
            p.swap(0, 2);
        }
        image::RgbaImage::from_raw(w as u32, h as u32, px)
    })();
    if !ii.hbmColor.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
    }
    if !ii.hbmMask.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
    }
    let _ = DestroyIcon(icon);
    result
}

#[cfg(not(windows))]
pub fn children(parent: &[u8], _hidden: bool) -> Vec<ShellItem> {
    if parent.len() > 2 {
        return Vec::new();
    }
    vec![ShellItem { key: "/".into(), name: "/".into(), path: Some(PathBuf::from("/")), pidl: vec![1, 0, 0], has_children: true, icon: None }]
}

#[cfg(not(windows))]
pub fn path_icon(_path: &Path) -> Option<image::RgbaImage> {
    None
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn desktop_lists_each_folder_once() {
        for hidden in [false, true] {
            let kids = super::children(&super::desktop_pidl(), hidden);
            let names: Vec<&str> = kids.iter().map(|k| k.name.as_str()).collect();
            println!("hidden={hidden}: {names:?}");
            let mut keys: Vec<String> = kids.iter().map(|k| k.key.to_lowercase()).collect();
            keys.sort();
            let before = keys.len();
            keys.dedup();
            assert_eq!(before, keys.len(), "a folder is listed twice: {names:?}");
        }
    }
}

#[cfg(windows)]
pub fn cloak_window(hwnd: isize, cloak: bool) -> bool {
    use windows::Win32::Foundation::{BOOL, HWND};
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK};

    let value = BOOL::from(cloak);
    unsafe {
        DwmSetWindowAttribute(
            HWND(hwnd as *mut _),
            DWMWA_CLOAK,
            std::ptr::from_ref(&value).cast(),
            size_of::<BOOL>() as u32,
        )
        .is_ok()
    }
}

#[cfg(not(windows))]
pub fn cloak_window(_hwnd: isize, _cloak: bool) -> bool {
    false
}
