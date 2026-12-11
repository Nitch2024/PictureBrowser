
use std::path::PathBuf;

#[cfg(windows)]
fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain(Some(0)).collect()
}

#[cfg(windows)]
pub fn verb(target: &std::ffi::OsStr, verb: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let v = wide(verb.as_ref());
    let f = wide(target);
    let r = unsafe { ShellExecuteW(HWND::default(), PCWSTR(v.as_ptr()), PCWSTR(f.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    if r.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!("Windows has no \"{verb}\" action for this file."))
    }
}

#[cfg(windows)]
pub fn drag_files(hwnd: isize, paths: &[PathBuf]) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE};
    use windows::Win32::UI::Shell::SHDoDragDrop;
    let Some(data) = files_data_object(paths) else { return false };
    unsafe { SHDoDragDrop(HWND(hwnd as *mut _), &data, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK).map(|e| e != DROPEFFECT_NONE).unwrap_or(false) }
}

#[cfg(windows)]
fn files_data_object(paths: &[PathBuf]) -> Option<windows::Win32::System::Com::IDataObject> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let mut pidls: Vec<*mut ITEMIDLIST> = Vec::new();
        for p in paths {
            let w = wide(p.as_os_str());
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            if SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut pidl, 0, None).is_ok() && !pidl.is_null() {
                pidls.push(pidl);
            }
        }
        if pidls.is_empty() {
            return None;
        }
        let list: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| *p as *const ITEMIDLIST).collect();
        let data: Option<IDataObject> = SHCreateShellItemArrayFromIDLists(&list).ok().and_then(|items| items.BindToHandler(None, &BHID_DataObject).ok());
        for p in pidls {
            CoTaskMemFree(Some(p as *const _));
        }
        data
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn dragged_files_offer_hdrop() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
        use windows::Win32::System::Ole::CF_HDROP;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
        let paths = vec![dir.join("sample.png"), dir.join("sample.jpg")];
        let data = super::files_data_object(&paths).expect("a data object for the files");
        let format = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
        let offered = unsafe { data.QueryGetData(&format) };
        assert!(offered.is_ok(), "CF_HDROP offered: {offered:?}");
    }
}

#[cfg(not(windows))]
pub fn drag_files(_hwnd: isize, _paths: &[PathBuf]) -> bool {
    false
}

#[cfg(windows)]
pub fn set_clipboard_files(paths: &[PathBuf], cut: bool) -> Result<(), String> {
    use windows::core::w;
    use windows::Win32::Foundation::{HANDLE, HWND};
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    let mut list: Vec<u16> = Vec::new();
    for p in paths {
        list.extend(wide(p.as_os_str()));
    }
    list.push(0);
    unsafe {
        let header: [u32; 5] = [20, 0, 0, 0, 1];
        let h = GlobalAlloc(GMEM_MOVEABLE, 20 + list.len() * 2).map_err(|e| e.message().to_string())?;
        let ptr = GlobalLock(h) as *mut u8;
        if ptr.is_null() {
            return Err("out of memory".into());
        }
        std::ptr::copy_nonoverlapping(header.as_ptr() as *const u8, ptr, 20);
        std::ptr::copy_nonoverlapping(list.as_ptr() as *const u8, ptr.add(20), list.len() * 2);
        let _ = GlobalUnlock(h);

        let effect = GlobalAlloc(GMEM_MOVEABLE, 4).map_err(|e| e.message().to_string())?;
        let ep = GlobalLock(effect) as *mut u32;
        if !ep.is_null() {
            *ep = if cut { 2 } else { 1 };
        }
        let _ = GlobalUnlock(effect);

        OpenClipboard(HWND::default()).map_err(|e| format!("The clipboard is busy ({})", e.message()))?;
        let _ = EmptyClipboard();
        let r = SetClipboardData(15, HANDLE(h.0));
        let fmt = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        let _ = SetClipboardData(fmt, HANDLE(effect.0));
        let _ = CloseClipboard();
        r.map(|_| ()).map_err(|e| e.message().to_string())
    }
}

#[cfg(windows)]
pub fn clipboard_files() -> Option<(Vec<PathBuf>, bool)> {
    use std::os::windows::ffi::OsStringExt;
    use windows::core::w;
    use windows::Win32::Foundation::{HGLOBAL, HWND};
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
    unsafe {
        OpenClipboard(HWND::default()).ok()?;
        let out = (|| {
            let h = GetClipboardData(15).ok()?;
            let drop = HDROP(h.0);
            let n = DragQueryFileW(drop, 0xFFFF_FFFF, None);
            let mut files = Vec::new();
            for i in 0..n {
                let len = DragQueryFileW(drop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(drop, i, Some(&mut buf));
                buf.truncate(len);
                files.push(PathBuf::from(std::ffi::OsString::from_wide(&buf)));
            }
            let fmt = RegisterClipboardFormatW(w!("Preferred DropEffect"));
            let cut = GetClipboardData(fmt)
                .ok()
                .map(|e| {
                    let g = HGLOBAL(e.0);
                    let p = GlobalLock(g) as *const u32;
                    let v = if p.is_null() { 0 } else { *p };
                    let _ = GlobalUnlock(g);
                    v & 2 != 0
                })
                .unwrap_or(false);
            Some((files, cut))
        })();
        let _ = CloseClipboard();
        out.filter(|(f, _)| !f.is_empty())
    }
}

#[cfg(not(windows))]
pub fn verb(target: &std::ffi::OsStr, _verb: &str) -> Result<(), String> {
    std::process::Command::new("xdg-open").arg(target).spawn().map(|_| ()).map_err(|e| e.to_string())
}
#[cfg(not(windows))]
pub fn set_clipboard_files(_paths: &[PathBuf], _cut: bool) -> Result<(), String> {
    Err("Copying files to the clipboard needs Windows.".into())
}
#[cfg(not(windows))]
pub fn clipboard_files() -> Option<(Vec<PathBuf>, bool)> {
    None
}

pub fn set_file_associations() -> Result<usize, String> {
    Err("File association changes are disabled in this build.".into())
}
