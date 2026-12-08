
use std::path::PathBuf;

const GALLERY_ICON: u16 = 51586;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    match icon_resources() {
        Ok(res) => {
            let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("icon.res");
            std::fs::write(&out, res).expect("write icon.res");
            println!("cargo:rustc-link-arg-bins={}", out.display());
        }
        Err(e) => println!("cargo:warning=no program icon: {e}"),
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    pub type Handle = *mut c_void;
    #[link(name = "kernel32")]
    extern "system" {
        pub fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
        pub fn FreeLibrary(module: Handle) -> i32;
        pub fn FindResourceW(module: Handle, name: *const u16, kind: *const u16) -> Handle;
        pub fn LoadResource(module: Handle, info: Handle) -> Handle;
        pub fn LockResource(data: Handle) -> *const u8;
        pub fn SizeofResource(module: Handle, info: Handle) -> u32;
    }
}

#[cfg(windows)]
fn resource(module: win::Handle, kind: u16, id: u16) -> Option<Vec<u8>> {
    unsafe {
        let info = win::FindResourceW(module, id as usize as *const u16, kind as usize as *const u16);
        if info.is_null() {
            return None;
        }
        let data = win::LockResource(win::LoadResource(module, info));
        let len = win::SizeofResource(module, info) as usize;
        (!data.is_null() && len > 0).then(|| std::slice::from_raw_parts(data, len).to_vec())
    }
}

#[cfg(windows)]
fn icon_resources() -> Result<Vec<u8>, String> {
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    const AS_DATAFILE_AND_IMAGE_RESOURCE: u32 = 0x2 | 0x20;
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let mut found = None;
    for dll in [format!(r"{system}\System32\shell32.dll"), format!(r"{system}\SystemResources\shell32.dll.mun")] {
        let wide: Vec<u16> = dll.encode_utf16().chain([0]).collect();
        let module = unsafe { win::LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), AS_DATAFILE_AND_IMAGE_RESOURCE) };
        if module.is_null() {
            continue;
        }
        if let Some(group) = resource(module, RT_GROUP_ICON, GALLERY_ICON) {
            let mut images = Vec::new();
            let count = u16::from_le_bytes([group[4], group[5]]) as usize;
            for i in 0..count {
                let e = 6 + i * 14;
                let id = u16::from_le_bytes([group[e + 12], group[e + 13]]);
                images.push(resource(module, RT_ICON, id).ok_or(format!("icon image {id} missing"))?);
            }
            found = Some((group, images));
        }
        unsafe { win::FreeLibrary(module) };
        if found.is_some() {
            break;
        }
    }
    let (mut group, images) = found.ok_or(format!("icon {GALLERY_ICON} not found in shell32"))?;
    let mut res = Vec::new();
    entry(&mut res, 0, 0, 0, &[]);
    for (i, img) in images.iter().enumerate() {
        let id = i as u16 + 1;
        group[6 + i * 14 + 12..6 + i * 14 + 14].copy_from_slice(&id.to_le_bytes());
        entry(&mut res, RT_ICON, id, 0x1010, img);
    }
    entry(&mut res, RT_GROUP_ICON, 1, 0x1030, &group);
    Ok(res)
}

#[cfg(not(windows))]
fn icon_resources() -> Result<Vec<u8>, String> {
    Err("icons are read from Windows' own files".into())
}

#[allow(dead_code)]
fn entry(res: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(32u32.to_le_bytes());
    for v in [0xFFFF, kind, 0xFFFF, name] {
        res.extend((v as u16).to_le_bytes());
    }
    res.extend(0u32.to_le_bytes());
    res.extend(flags.to_le_bytes());
    res.extend((if kind == 0 { 0u16 } else { 0x0409u16 }).to_le_bytes());
    res.extend(0u32.to_le_bytes());
    res.extend(0u32.to_le_bytes());
    res.extend(data);
    while res.len() % 4 != 0 {
        res.push(0);
    }
}
