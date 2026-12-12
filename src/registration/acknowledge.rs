//! Acknowledge the handlers registered for an extension so Windows does not
//! stop and ask "how do you want to open this file?".
//!
//! # Why
//!
//! `windows.storage!CBindAndInvokeStaticVerb::ConfirmUserChoiceIfNewHandlersAvailable`
//! (RVA 0x319740) decides to launch `OpenWith` instead of the chosen handler:
//!
//! ```text
//! 0x18031985b  mov   rdx, [rbx+0x100]
//! 0x180319862  call  0x1801c0880          ; returns AL
//! 0x180319867  test  al, al
//! 0x180319869  jz    0x180319877          ; 0 -> no picker
//! 0x18031986b  mov   rcx, rbx
//! 0x18031986e  call  0x18051d9a0          ; InvokeOpenWith -> picker
//! ```
//!
//! and the gate at `0x1801c0880` is:
//!
//! ```c
//! SHAssocEnumHandlers(ext, 0x1000, &enum);
//! while (enum->Next(1, &handler, &got) == S_OK)
//!     if (handler->vtbl[4](handler, &out) >= 0) return 1;
//! return 0;
//! ```
//!
//! `0x1000` selects handlers the user has never acknowledged. When that set is
//! non-empty the picker is shown; when it is empty the association opens
//! directly. Measured on this machine:
//!
//! ```text
//! .psd  -> XnView MP, GIMP 3.2.8, PhotoCraft   (prompts)
//! .jpg  -> (empty)                             (opens)
//! .pgm  -> (empty)                             (opens)
//! ```
//!
//! The acknowledgement record is
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\ApplicationAssociationToasts`
//! with values named `<ProgId>_<extension>` (DWORD 0). Writing those three for
//! `.psd` made the enumeration empty and the picker stopped.

#![cfg(windows)]

use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD,
};

const TOASTS: &str = r"Software\Microsoft\Windows\CurrentVersion\ApplicationAssociationToasts";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn open(root: HKEY, path: &str, access: u32) -> Option<HKEY> {
    let p = wide(path);
    let mut key: HKEY = std::ptr::null_mut();
    if RegOpenKeyExW(root, p.as_ptr(), 0, access, &mut key) != 0 || key.is_null() {
        None
    } else {
        Some(key)
    }
}

/// Value names under `path` (the `OpenWithProgids` list).
unsafe fn value_names(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(key) = open(HKEY_CLASSES_ROOT, path, KEY_READ) else {
        return out;
    };
    let mut i = 0u32;
    loop {
        let mut name = [0u16; 512];
        let mut len = name.len() as u32;
        let rc = RegEnumValueW(
            key, i, name.as_mut_ptr(), &mut len, std::ptr::null_mut(),
            std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(),
        );
        if rc != 0 {
            break;
        }
        out.push(String::from_utf16_lossy(&name[..len as usize]));
        i += 1;
    }
    RegCloseKey(key);
    out
}

/// Every `HKCR` class whose name ends with `<extension>` — this is where
/// registrations such as `XnViewMP.psd` live, which do not appear in the
/// extension's `OpenWithProgids`.
unsafe fn classes_for(extension: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(root) = open(HKEY_CLASSES_ROOT, "", KEY_READ) else {
        return out;
    };
    let suffix = extension.to_ascii_lowercase();
    let mut i = 0u32;
    loop {
        let mut name = [0u16; 512];
        let mut len = name.len() as u32;
        let rc = RegEnumKeyExW(
            root, i, name.as_mut_ptr(), &mut len, std::ptr::null_mut(),
            std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(),
        );
        if rc != 0 {
            break;
        }
        let text = String::from_utf16_lossy(&name[..len as usize]);
        if text.to_ascii_lowercase().ends_with(&suffix) {
            out.push(text);
        }
        i += 1;
    }
    RegCloseKey(root);
    out
}

unsafe fn toast_key() -> Option<HKEY> {
    let p = wide(TOASTS);
    let mut key: HKEY = std::ptr::null_mut();
    let mut disp = 0u32;
    let rc = windows_sys::Win32::System::Registry::RegCreateKeyExW(
        HKEY_CURRENT_USER,
        p.as_ptr(),
        0,
        std::ptr::null(),
        0,
        KEY_WRITE | KEY_READ,
        std::ptr::null(),
        &mut key,
        &mut disp,
    );
    if rc != 0 || key.is_null() {
        None
    } else {
        Some(key)
    }
}

unsafe fn write_toast(key: HKEY, name: &str) -> bool {
    let n = wide(name);
    let zero = 0u32;
    RegSetValueExW(
        key,
        n.as_ptr(),
        0,
        REG_DWORD,
        (&zero as *const u32).cast(),
        4,
    ) == 0
}

/// Record `<ProgId>_<extension>` for every handler registered for `extension`,
/// so Windows no longer treats them as newly available.
///
/// Returns the number of toast entries written.
pub fn acknowledge_handlers(extension: &str) -> Result<usize, String> {
    if !extension.starts_with('.') {
        return Err(format!("not an extension: {extension}"));
    }

    let mut candidates: Vec<String> = Vec::new();

    unsafe {
        // ProgIds explicitly listed for the extension (HKCR merges HKLM + HKCU).
        for name in value_names(&format!("\\.{}\\OpenWithProgids", &extension[1..])) {
            candidates.push(name);
        }
        // Class registrations of the form `<Something><extension>`.
        candidates.extend(classes_for(extension));

        let Some(toasts) = toast_key() else {
            return Err("cannot open ApplicationAssociationToasts".into());
        };

        let mut written = 0usize;
        candidates.sort();
        candidates.dedup();
        for progid in &candidates {
            let value = format!("{progid}_{extension}");
            if write_toast(toasts, &value) {
                written += 1;
            }
        }
        RegCloseKey(toasts);
        Ok(written)
    }
}
