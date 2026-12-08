
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

fn pipe_name() -> String {
    let user: String = std::env::var("USERNAME").unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    format!(r"\\.\pipe\PictureBrowser-{user}")
}

#[cfg(windows)]
pub fn hand_over(path: &Path) -> bool {
    use std::io::{Read, Write};
    let Ok(mut pipe) = std::fs::OpenOptions::new().read(true).write(true).open(pipe_name()) else { return false };
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY);
    }
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let message = format!("{}\n", path.to_string_lossy());
    if pipe.write_all(message.as_bytes()).is_err() {
        return false;
    }
    let mut answer = [0u8; 1];
    pipe.read_exact(&mut answer).is_ok() && answer[0] == b'Y'
}

#[cfg(not(windows))]
pub fn hand_over(_path: &Path) -> bool {
    false
}

#[cfg(windows)]
pub fn listen(ctx: egui::Context, mode: Arc<AtomicU8>) -> Option<Receiver<PathBuf>> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED};
    use windows::Win32::Storage::FileSystem::{FlushFileBuffers, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
    use windows::Win32::System::Pipes::*;

    let wide: Vec<u16> = pipe_name().encode_utf16().chain(Some(0)).collect();
    let pipe = unsafe {
        CreateNamedPipeW(PCWSTR(wide.as_ptr()), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 4096, 4096, 0, None)
    };
    if pipe.is_invalid() {
        return None;
    }
    let raw = pipe.0 as isize;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let pipe = windows::Win32::Foundation::HANDLE(raw as *mut _);
        loop {
            unsafe {
                if let Err(e) = ConnectNamedPipe(pipe, None) {
                    if e.code() != ERROR_PIPE_CONNECTED.to_hresult() {
                        let _ = CloseHandle(pipe);
                        return;
                    }
                }
                let mut line = Vec::new();
                let mut buf = [0u8; 1024];
                while !line.ends_with(b"\n") && line.len() < 64 * 1024 {
                    let mut got = 0u32;
                    if ReadFile(pipe, Some(&mut buf), Some(&mut got), None).is_err() || got == 0 {
                        break;
                    }
                    line.extend_from_slice(&buf[..got as usize]);
                }
                let path = String::from_utf8_lossy(&line).trim().to_string();
                let take = !path.is_empty() && mode.load(Ordering::Relaxed) != 2;
                if take {
                    let _ = tx.send(PathBuf::from(path));
                    ctx.request_repaint();
                }
                let _ = WriteFile(pipe, Some(if take { b"Y" } else { b"N" }), None, None);
                let _ = FlushFileBuffers(pipe);
                let _ = DisconnectNamedPipe(pipe);
            }
        }
    });
    Some(rx)
}

#[cfg(not(windows))]
pub fn listen(_ctx: egui::Context, _mode: Arc<AtomicU8>) -> Option<Receiver<PathBuf>> {
    None
}

#[cfg(all(test, windows))]
mod tests {
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::Arc;

    #[test]
    fn hands_images_to_the_running_copy() {
        let mode = Arc::new(AtomicU8::new(0));
        let Some(rx) = super::listen(egui::Context::default(), mode.clone()) else {
            eprintln!("another Picture Browser is listening; skipped");
            return;
        };
        let image = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples").join("sample.png");
        assert!(super::hand_over(&image), "the running copy should take the image");
        let got = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("image handed over");
        assert_eq!(got.file_name(), image.file_name());
        mode.store(2, Ordering::Relaxed);
        assert!(!super::hand_over(&image), "Images in new window: the new copy opens its own window");
        assert!(rx.try_recv().is_err());
    }
}
