
use std::path::PathBuf;

#[cfg(windows)]
fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain(Some(0)).collect()
}

/// Read a `REG_SZ` value, returning `None` when the key or value is absent.
#[cfg(windows)]
fn registry_string(key: &str, name: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CLASSES_ROOT, RRF_RT_REG_SZ};

    let key = wide(std::ffi::OsStr::new(key));
    let name = wide(std::ffi::OsStr::new(name));
    let mut size = 0u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if status.is_err() || size < 2 {
        return None;
    }
    let mut buffer = vec![0u16; (size as usize) / 2];
    let status = unsafe {
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.is_err() {
        return None;
    }
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    let value = String::from_utf16_lossy(&buffer[..end]);
    if value.is_empty() { None } else { Some(value) }
}

/// Whether `HKCR\<extension>` resolves to a class that has a runnable
/// `shell\open\command`.
///
/// When it does not, the shell has no command to execute and falls back to its
/// unknown-type handler - CLSID `{E44E9428-BDBC-4987-A099-40DC8FD255E7}`
/// ("Execute Unknown"), whose `LocalServer32` is `OpenWith.exe`, i.e. the
/// "Pick an app" dialog. An extension whose class default points at such a stub
/// always prompts, however correct its `UserChoice` is.
#[cfg(windows)]
fn extension_has_runnable_class(extension: &str) -> bool {
    let Some(class) = registry_string(extension, "") else {
        // No default class at all: UserChoice governs, so leave it alone.
        return true;
    };
    registry_string(&format!(r"{class}\shell\open\command"), "").is_some()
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

#[cfg(windows)]
pub fn set_file_associations() -> Result<usize, String> {
    use std::ffi::{OsStr, OsString};
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let mut command = OsString::from("\"");
    command.push(exe.as_os_str());
    command.push("\" \"%1\"");

    const PROG_ID: &str = "PictureBrowser.Image";
    const CAPABILITIES: &str = r"Software\PictureBrowser\Capabilities";
    let prog_key = format!(r"Software\Classes\{PROG_ID}");
    set_registry_string(&prog_key, "", OsStr::new("Picture Browser image"))?;
    let mut icon = OsString::from("\"");
    icon.push(exe.as_os_str());
    icon.push("\",0");
    set_registry_string(&format!(r"{prog_key}\DefaultIcon"), "", &icon)?;
    set_registry_string(&format!(r"{prog_key}\shell\open\command"), "", &command)?;

    // Without these, Windows labels the entry with the executable's file name
    // ("Picture Browser.exe") in Open with and Default apps. FriendlyApplicationName
    // supplies the display name; FriendlyTypeName names the file type itself, so
    // Windows does not fall back to something like "JPG file".
    set_registry_string(&prog_key, "FriendlyApplicationName", OsStr::new("Picture Browser"))?;
    set_registry_string(&prog_key, "FriendlyTypeName", OsStr::new("Picture Browser image"))?;
    set_registry_string(&format!(r"{prog_key}\Application"), "ApplicationName", OsStr::new("Picture Browser"))?;
    set_registry_string(&format!(r"{prog_key}\Application"), "ApplicationDescription", OsStr::new("Browse, view, and edit images."))?;
    set_registry_string(&format!(r"{prog_key}\Application"), "ApplicationCompany", OsStr::new("Picture Browser"))?;

    // Windows creates a Applications\<exe-name> key on first Open with, named
    // after the executable and carrying whatever path ran then. Re-point it at
    // this build so the entry does not launch a stale binary, and give it the
    // friendly name so it does not display as an .exe file name.
    if let Some(stem) = exe.file_name() {
        let mut app = OsString::from(r"Software\Classes\Applications\");
        app.push(stem);
        let app = app.to_string_lossy().into_owned();
        set_registry_string(&app, "FriendlyAppName", OsStr::new("Picture Browser"))?;
        set_registry_string(&format!(r"{app}\shell\open\command"), "", &command)?;
    }

    set_registry_string(CAPABILITIES, "ApplicationName", OsStr::new("Picture Browser"))?;
    set_registry_string(CAPABILITIES, "ApplicationDescription", OsStr::new("Browse, view, and edit images."))?;
    let associations = format!(r"{CAPABILITIES}\FileAssociations");
    let mut claimed = Vec::new();
    // `.pdf` is not in `Format::EXTENSIONS` because no image decoder handles it -
    // it opens in the PDF viewer (`pdf::is_pdf`) - but it still has to be
    // registered so Windows has an association for the type.
    const EXTRA: &[&str] = &["pdf"];
    let groups = crate::decode::Format::EXTENSIONS
        .iter()
        .map(|(extensions, _)| *extensions)
        .chain(EXTRA.iter().copied());
    for extensions in groups {
        for extension in extensions.split_whitespace() {
            let extension = format!(".{extension}");
            set_registry_string(&associations, &extension, OsStr::new(PROG_ID))?;
            let open_with = format!(r"Software\Classes\{extension}\OpenWithProgids");
            set_registry_string(&open_with, PROG_ID, OsStr::new(""))?;
            // If the extension's own class resolves to something without an open
            // verb (for example a bare "pngfile" stub), the shell cannot launch
            // anything and shows the "Pick an app" dialog. Point those extensions
            // at our ProgId, which does have shell\open\command.
            if !extension_has_runnable_class(&extension) {
                set_registry_string(&format!(r"Software\Classes\{extension}"), "", OsStr::new(PROG_ID))?;
            }
            claimed.push(extension);
        }
    }
    set_registry_string(r"Software\RegisteredApplications", "Picture Browser", OsStr::new(CAPABILITIES))?;
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };

    // The ProgId is now registered, so Windows will accept UserChoiceLatest.
    // Write it directly; fall back to the Settings UI for extensions Windows
    // protects (UCPD) or any other refusal.
    let (mut written, mut failures) = (0usize, Vec::new());
    for extension in &claimed {
        match crate::registration::Association::set(extension, PROG_ID) {
            Ok(_) => written += 1,
            Err(err) => failures.push(format!("{extension}: {err}")),
        }
    }

    // The shell raises the "how do you want to open this file" picker when a
    // handler is available that the user has never acknowledged:
    // CBindAndInvokeStaticVerb::ConfirmUserChoiceIfNewHandlersAvailable tests
    // SHAssocEnumHandlers(ext, 0x1000) and calls InvokeOpenWith when non-empty.
    // Record the acknowledgement for every registered handler first.
    for extension in &claimed {
        let _ = crate::registration::acknowledge_handlers(extension);
    }

    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };

    if failures.is_empty() {
        return Ok(claimed.len());
    }
    if written == 0 {
        // Nothing stuck: hand off to Settings, as before.
        return verb(OsStr::new("ms-settings:defaultapps?registeredAppUser=Picture%20Browser"), "open")
            .or_else(|_| verb(OsStr::new("ms-settings:defaultapps"), "open"))
            .map(|()| claimed.len());
    }
    // A partial failure is reported rather than silently opening Settings, so
    // the user knows some types did not stick. Keep the list short so the
    // message box stays readable.
    let mut parts = Vec::new();
    if !failures.is_empty() {
        let shown = failures.iter().take(5).cloned().collect::<Vec<_>>().join("\n");
        let more = failures.len().saturating_sub(5);
        parts.push(format!(
            "Windows refused {failed} association{s}:\n{shown}{tail}",
            failed = failures.len(),
            s = if failures.len() == 1 { "" } else { "s" },
            tail = if more > 0 { format!("\n...and {more} more") } else { String::new() },
        ));
    }
    Err(format!(
        "Registered {written} of {} image types.\n\n{}",
        claimed.len(),
        parts.join("\n\n")
    ))
}

#[cfg(windows)]
fn set_registry_string(key: &str, name: &str, value: &std::ffi::OsStr) -> Result<(), String> {
    use std::ffi::OsStr;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};

    let key_wide = wide(OsStr::new(key));
    let name = wide(OsStr::new(name));
    let value = wide(value);
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key_wide.as_ptr()),
            PCWSTR(name.as_ptr()),
            REG_SZ.0,
            Some(value.as_ptr().cast()),
            (value.len() * size_of::<u16>()) as u32,
        )
    }
    .ok()
    .map_err(|err| format!("Could not update {key}: {err}"))
}

#[cfg(not(windows))]
pub fn set_file_associations() -> Result<usize, String> {
    Err("File associations are available on Windows.".into())
}
