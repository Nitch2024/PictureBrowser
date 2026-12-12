use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::S_OK;
use windows::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_NONE, ASSOCSTR_EXECUTABLE};

pub fn is_current_default(extension: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let extension: Vec<_> = OsStr::new(extension).encode_wide().chain([0]).collect();
    let extension = PCWSTR(extension.as_ptr());
    let mut len = 0;
    unsafe {
        let _ = AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_EXECUTABLE,
            extension,
            PCWSTR::null(),
            PWSTR::null(),
            &mut len,
        );
        if len == 0 {
            return false;
        }
        let mut buffer = vec![0; len as usize];
        if AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_EXECUTABLE,
            extension,
            PCWSTR::null(),
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        ) != S_OK
        {
            return false;
        }
        let handler = String::from_utf16_lossy(&buffer[..len.saturating_sub(1) as usize]);
        handler.eq_ignore_ascii_case(&exe.to_string_lossy())
            || std::fs::canonicalize(handler)
                .ok()
                .zip(std::fs::canonicalize(exe).ok())
                .is_some_and(|(a, b)| {
                    a.to_string_lossy()
                        .eq_ignore_ascii_case(&b.to_string_lossy())
                })
    }
}

pub fn open_remaining(
    extensions: Vec<String>,
    ctx: egui::Context,
) -> std::sync::mpsc::Receiver<Vec<String>> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let errors = match PickerFiles::new() {
            Ok(files) => {
                let mut errors = Vec::new();
                for extension in extensions
                    .into_iter()
                    .filter(|ext| !is_current_default(ext))
                {
                    if let Err(error) = files.open(&extension) {
                        errors.push(format!(
                            "Could not finish the Windows picker for {extension}. {error}"
                        ));
                        break;
                    }
                }
                errors
            }
            Err(error) => vec![format!("Could not prepare the Windows picker. {error}")],
        };
        let _ = sender.send(errors);
        ctx.request_repaint();
    });
    receiver
}

const PICKER_DIRECTORY_PREFIX: &str = "PictureBrowser-OpenWith-";
const PICKER_FILE_PREFIX: &str = "Picture Browser association test.";

pub fn is_picker_file(path: &std::path::Path) -> bool {
    let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    let Some(directory) = path.parent() else {
        return false;
    };
    let Some(tag) = directory
        .file_name()
        .and_then(OsStr::to_str)
        .and_then(|name| name.strip_prefix(PICKER_DIRECTORY_PREFIX))
    else {
        return false;
    };
    let Some((pid, timestamp)) = tag.split_once('-') else {
        return false;
    };
    if !file_name
        .strip_prefix(PICKER_FILE_PREFIX)
        .is_some_and(|ext| !ext.is_empty())
        || pid.parse::<u32>().is_err()
        || timestamp.parse::<u128>().is_err()
    {
        return false;
    }
    // The picker can close and remove its files before the new process starts.
    // Resolve only the temp root, which survives the picker.
    let temp = std::env::temp_dir();
    directory.parent().is_some_and(|root| {
        root == temp
            || std::fs::canonicalize(root)
                .ok()
                .zip(std::fs::canonicalize(&temp).ok())
                .is_some_and(|(root, temp)| root == temp)
    })
}

struct PickerFiles {
    directory: std::path::PathBuf,
}

impl PickerFiles {
    fn new() -> std::io::Result<Self> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "{PICKER_DIRECTORY_PREFIX}{}-{now}",
            std::process::id()
        ));
        std::fs::create_dir(&directory)?;
        Ok(Self { directory })
    }

    fn open(&self, extension: &str) -> Result<(), String> {
        let previous = picker_processes().map_err(|err| err.to_string())?;
        let file = self.directory.join(format!(
            "{PICKER_FILE_PREFIX}{}",
            extension.trim_start_matches('.')
        ));
        std::fs::File::create_new(&file).map_err(|err| err.to_string())?;
        let result = open_picker(&file, &previous);
        let _ = std::fs::remove_file(&file);
        result
    }
}

impl Drop for PickerFiles {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.directory);
    }
}

fn open_picker(path: &std::path::Path, previous: &[u32]) -> Result<(), String> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_CLASSNAME, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
        SHELLEXECUTEINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE,
    };

    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut request = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_CLASSNAME | SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("openas"),
        lpFile: PCWSTR(path.as_ptr()),
        lpClass: w!("Unknown"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut request) }.map_err(|err| err.to_string())?;

    // The shell's DelegateExecute handler can launch the picker without
    // returning a process handle. Wait for the new picker before advancing.
    let handle = if request.hProcess.is_invalid() {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let processes = picker_processes().map_err(|err| err.to_string())?;
            if let Some(handle) = processes
                .into_iter()
                .filter(|pid| !previous.contains(pid))
                .map(|pid| unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) })
                .find(|handle| !handle.is_null())
            {
                break handle;
            }
            if std::time::Instant::now() >= deadline {
                return Err("Windows did not expose a picker process to wait for.".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    } else {
        request.hProcess.0
    };
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    if unsafe { WaitForSingleObject(handle.as_raw_handle(), INFINITE) } != WAIT_OBJECT_0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

fn picker_processes() -> std::io::Result<Vec<u32>> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error());
    }
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    if unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut processes = Vec::new();
    loop {
        let end = entry
            .szExeFile
            .iter()
            .position(|&ch| ch == 0)
            .unwrap_or(entry.szExeFile.len());
        if String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case("OpenWith.exe") {
            processes.push(entry.th32ProcessID);
        }
        if unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) } == 0 {
            return Ok(processes);
        }
    }
}
