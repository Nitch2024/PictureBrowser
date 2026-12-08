
use crate::decode::Format;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub format: Option<Format>,
    #[allow(dead_code)]
    pub hidden: bool,
    pub props: String,
    pub description: String,
}

impl Entry {
    pub fn ext(&self) -> String {
        self.path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
    }
    pub fn type_name(&self) -> String {
        if self.is_dir {
            "File Folder".into()
        } else if let Some(f) = self.format {
            format!("{} Image", f.name())
        } else {
            let e = self.ext().to_ascii_uppercase();
            if e.is_empty() { "File".into() } else { format!("{e} File") }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Debug)]
pub enum SortBy {
    Extension,
    Name,
    Size,
    Type,
    Date,
    ImageProperties,
    Description,
}

impl SortBy {
    pub const ALL: [SortBy; 7] = [SortBy::Extension, SortBy::Name, SortBy::Size, SortBy::Type, SortBy::Date, SortBy::ImageProperties, SortBy::Description];
    pub fn label(self) -> &'static str {
        match self {
            SortBy::Extension => "by Extension",
            SortBy::Name => "by Name",
            SortBy::Size => "by Size",
            SortBy::Type => "by Type",
            SortBy::Date => "by Date",
            SortBy::ImageProperties => "by Image Properties",
            SortBy::Description => "by Description",
        }
    }
}

#[cfg(windows)]
fn is_hidden(meta: &std::fs::Metadata, name: &str) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    meta.file_attributes() & (HIDDEN | SYSTEM) != 0 || name.starts_with('.')
}
#[cfg(not(windows))]
fn is_hidden(_meta: &std::fs::Metadata, name: &str) -> bool {
    name.starts_with('.')
}

pub fn list(dir: &Path, show_hidden: bool, images_only: bool) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    let descriptions = read_descriptions(dir);
    for item in std::fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        let path = item.path();
        let Ok(meta) = item.metadata() else { continue };
        let name = item.file_name().to_string_lossy().to_string();
        let hidden = is_hidden(&meta, &name) || name.eq_ignore_ascii_case(DESCRIPTIONS);
        if hidden && !show_hidden {
            continue;
        }
        let is_dir = meta.is_dir();
        let format = if is_dir { None } else { Format::from_path(&path) };
        if images_only && !is_dir && format.is_none() {
            continue;
        }
        let description = descriptions.get(&name.to_lowercase()).cloned().unwrap_or_default();
        out.push(Entry { path, name, is_dir, size: if is_dir { 0 } else { meta.len() }, modified: meta.modified().ok(), format, hidden, props: String::new(), description });
    }
    Ok(out)
}

pub fn sort(entries: &mut [Entry], by: SortBy, reverse: bool) {
    entries.sort_by(|a, b| {
        let dirs = b.is_dir.cmp(&a.is_dir);
        if dirs != std::cmp::Ordering::Equal {
            return dirs;
        }
        let name = || natural_cmp(&a.name, &b.name);
        let ord = match by {
            SortBy::Name => name(),
            SortBy::Description => a.description.to_lowercase().cmp(&b.description.to_lowercase()).then_with(name),
            SortBy::Extension => a.ext().cmp(&b.ext()).then_with(name),
            SortBy::Size => a.size.cmp(&b.size).then_with(name),
            SortBy::Type => a.type_name().cmp(&b.type_name()).then_with(name),
            SortBy::Date => a.modified.cmp(&b.modified).then_with(name),
            SortBy::ImageProperties => a.props.cmp(&b.props).then_with(name),
        };
        if reverse { ord.reverse() } else { ord }
    });
}

pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(|c| c.is_ascii_digit()) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(|c| c.is_ascii_digit()) {
                    nb.push(c);
                    bi.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

pub fn roots() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        (b'A'..=b'Z').map(|c| PathBuf::from(format!("{}:\\", c as char))).filter(|p| p.exists()).collect()
    }
    #[cfg(not(windows))]
    {
        vec![PathBuf::from("/")]
    }
}

pub fn drive_label(root: &Path) -> String {
    let letter = root.to_string_lossy().trim_end_matches(['\\', '/']).to_string();
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = root.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut name = [0u16; 261];
        let ok = unsafe {
            windows::Win32::Storage::FileSystem::GetVolumeInformationW(windows::core::PCWSTR(wide.as_ptr()), Some(&mut name), None, None, None, None)
        };
        if ok.is_ok() {
            let len = name.iter().position(|&c| c == 0).unwrap_or(0);
            let label = String::from_utf16_lossy(&name[..len]);
            if !label.is_empty() {
                return format!("{label} ({letter})");
            }
        }
    }
    format!("({letter})")
}

pub fn display_name(p: &Path) -> String {
    match p.file_name() {
        Some(n) => n.to_string_lossy().to_string(),
        None => p.to_string_lossy().trim_end_matches(['\\', '/']).to_string(),
    }
}

pub fn human_size(bytes: u64) -> String {
    let kb = (bytes + 1023) / 1024;
    let mut s = kb.to_string();
    let mut i = s.len() as isize - 3;
    while i > 0 {
        s.insert(i as usize, ',');
        i -= 3;
    }
    format!("{s} KB")
}

pub fn human_total(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64)
    } else {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    }
}

pub fn format_time(t: Option<SystemTime>) -> String {
    let Some(t) = t else { return String::new() };
    let Ok(d) = t.duration_since(SystemTime::UNIX_EPOCH) else { return String::new() };
    let secs = d.as_secs() as i64;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let dd = doy - (153 * mp + 2) / 5 + 1;
    let mm = if mp < 10 { mp + 3 } else { mp - 9 };
    let yy = if mm <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", yy, mm, dd, rem / 3600, (rem % 3600) / 60)
}

pub fn format_local_time(t: Option<SystemTime>) -> String {
    let Some(t) = t else { return String::new() };
    let Ok(d) = t.duration_since(SystemTime::UNIX_EPOCH) else { return String::new() };
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
        let ticks = (d.as_secs() + 11_644_473_600) * 10_000_000 + d.subsec_nanos() as u64 / 100;
        let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
        let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        unsafe {
            if FileTimeToSystemTime(&ft, &mut utc).is_ok() && SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_ok() {
                let h = local.wHour % 12;
                let ampm = if local.wHour < 12 { "AM" } else { "PM" };
                return format!("{}/{}/{} {}:{:02}:{:02} {ampm}", local.wMonth, local.wDay, local.wYear, if h == 0 { 12 } else { h }, local.wMinute, local.wSecond);
            }
        }
    }
    let _ = d;
    format_time(Some(t))
}

#[cfg(windows)]
pub fn delete(paths: &[PathBuf], recycle: bool) -> Result<(), String> {
    use windows::Win32::UI::Shell::*;
    let mut wide: Vec<u16> = Vec::new();
    for p in paths {
        wide.extend(p.as_os_str().encode_wide_vec());
        wide.push(0);
    }
    wide.push(0);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(wide.as_ptr()),
        fFlags: if recycle { (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT).0 as u16 } else { (FOF_NOCONFIRMATION | FOF_SILENT).0 as u16 },
        ..Default::default()
    };
    let r = unsafe { SHFileOperationW(&mut op) };
    if r != 0 || op.fAnyOperationsAborted.as_bool() {
        Err(format!("Delete failed (code {r})"))
    } else {
        Ok(())
    }
}

#[cfg(windows)]
trait EncodeWideVec {
    fn encode_wide_vec(&self) -> Vec<u16>;
}
#[cfg(windows)]
impl EncodeWideVec for std::ffi::OsStr {
    fn encode_wide_vec(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().collect()
    }
}

#[cfg(not(windows))]
pub fn delete(paths: &[PathBuf], _recycle: bool) -> Result<(), String> {
    for p in paths {
        if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }.map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn pictures_folder() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    if let Some(h) = home {
        let pics = h.join("Pictures");
        if pics.is_dir() {
            return pics;
        }
        return h;
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub const DESCRIPTIONS: &str = "descript.ion";

fn parse_description_line(line: &str) -> Option<(String, String)> {
    let line = line.trim_end_matches(['\r', '\n']);
    let (name, rest) = if let Some(r) = line.strip_prefix('"') {
        let end = r.find('"')?;
        (&r[..end], &r[end + 1..])
    } else {
        let end = line.find(' ').unwrap_or(line.len());
        (&line[..end], &line[end..])
    };
    (!name.is_empty()).then(|| (name.to_string(), rest.trim().to_string()))
}

pub fn read_descriptions(dir: &Path) -> std::collections::HashMap<String, String> {
    let Ok(bytes) = std::fs::read(dir.join(DESCRIPTIONS)) else { return Default::default() };
    String::from_utf8_lossy(&bytes).lines().filter_map(parse_description_line).map(|(n, d)| (n.to_lowercase(), d)).collect()
}

pub fn write_descriptions(dir: &Path, names: &[String], text: &str, hidden: bool) -> Result<(), String> {
    let file = dir.join(DESCRIPTIONS);
    let old = std::fs::read(&file).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default();
    let lower: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    let mut lines: Vec<String> = old
        .lines()
        .filter(|l| parse_description_line(l).map_or(true, |(n, _)| !lower.contains(&n.to_lowercase())))
        .map(str::to_string)
        .collect();
    let text = text.replace(['\r', '\n'], " ");
    if !text.trim().is_empty() {
        for n in names {
            let name = if n.contains(' ') { format!("\"{n}\"") } else { n.clone() };
            lines.push(format!("{name} {}", text.trim()));
        }
    }
    if lines.is_empty() {
        let _ = std::fs::remove_file(&file);
        return Ok(());
    }
    set_hidden(&file, false);
    std::fs::write(&file, lines.join("\r\n") + "\r\n").map_err(|e| format!("Could not save the description: {e}"))?;
    if hidden {
        set_hidden(&file, true);
    }
    Ok(())
}

pub fn unique_in(dir: &Path, name: &std::ffi::OsStr) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let p = Path::new(name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|c| !c.exists()).unwrap()
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for item in std::fs::read_dir(from)? {
            let item = item?;
            copy_tree(&item.path(), &to.join(item.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

pub fn transfer(paths: &[PathBuf], dest: &Path, move_them: bool, duplicates: u8, skip_identical: bool) -> (Vec<PathBuf>, Vec<String>) {
    let mut done = Vec::new();
    let mut errors = Vec::new();
    for src in paths {
        let Some(name) = src.file_name() else { continue };
        if move_them && src.parent() == Some(dest) {
            continue;
        }
        if src.is_dir() && dest.starts_with(src) {
            errors.push(format!("{}: a folder can't go inside itself", display_name(src)));
            continue;
        }
        let existing = dest.join(name);
        let to = if existing.exists() {
            if skip_identical && same_content(src, &existing) {
                continue;
            }
            match duplicates {
                2 => continue,
                1 if !existing.is_dir() => {
                    if let Err(e) = std::fs::remove_file(&existing) {
                        errors.push(format!("{}: {e}", display_name(&existing)));
                        continue;
                    }
                    existing
                }
                _ => unique_in(dest, name),
            }
        } else {
            existing
        };
        let result = if move_them {
            std::fs::rename(src, &to).or_else(|_| copy_tree(src, &to).and_then(|_| if src.is_dir() { std::fs::remove_dir_all(src) } else { std::fs::remove_file(src) }))
        } else {
            copy_tree(src, &to)
        };
        match result {
            Ok(()) => done.push(to),
            Err(e) => errors.push(format!("{}: {e}", display_name(src))),
        }
    }
    (done, errors)
}
#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pb-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn descriptions_round_trip() {
        let d = temp("desc");
        write_descriptions(&d, &["a.jpg".into(), "my photo.avif".into()], "Sunset at the lake", true).unwrap();
        let m = read_descriptions(&d);
        assert_eq!(m.get("a.jpg").map(String::as_str), Some("Sunset at the lake"));
        assert_eq!(m.get("my photo.avif").map(String::as_str), Some("Sunset at the lake"));
        write_descriptions(&d, &["a.jpg".into()], "", true).unwrap();
        let m = read_descriptions(&d);
        assert!(m.get("a.jpg").is_none());
        assert!(m.contains_key("my photo.avif"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn copy_and_move_keep_both_names() {
        let src = temp("src");
        let dst = temp("dst");
        std::fs::write(src.join("x.webp"), b"1").unwrap();
        std::fs::write(dst.join("x.webp"), b"old").unwrap();
        let (done, errs) = transfer(&[src.join("x.webp")], &dst, false, 3, false);
        assert!(errs.is_empty());
        assert_eq!(done[0], dst.join("x (2).webp"));
        let (done, errs) = transfer(&[src.join("x.webp")], &dst, true, 3, false);
        assert!(errs.is_empty());
        assert_eq!(done[0], dst.join("x (3).webp"));
        assert!(!src.join("x.webp").exists());
        let _ = std::fs::remove_dir_all(&src);
        let _ = std::fs::remove_dir_all(&dst);
    }
}

fn same_content(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(ma), Ok(mb)) if ma.is_file() && mb.is_file() && ma.len() == mb.len() => std::fs::read(a).ok() == std::fs::read(b).ok(),
        _ => false,
    }
}
fn set_hidden(path: &Path, on: bool) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if path.exists() {
            let _ = std::process::Command::new("attrib").arg(if on { "+h" } else { "-h" }).arg(path).creation_flags(0x0800_0000).status();
        }
    }
    #[cfg(not(windows))]
    let _ = (path, on);
}