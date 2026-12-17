
use crate::decode;
use image::RgbaImage;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub enum Done {
    Thumb { path: PathBuf, kind: ThumbKind, generation: u64, result: Result<(RgbaImage, String), String> },
    Info { path: PathBuf, generation: u64, props: String },
    Full { path: PathBuf, #[allow(dead_code)] ticket: u64, result: Result<decode::Decoded, String>, secs: f32 },
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ThumbKind {
    Thumb,
    Preview,
}

struct Job {
    path: PathBuf,
    kind: ThumbKind,
    w: u32,
    h: u32,
    generation: u64,
}

pub struct Loader {
    jobs: Arc<Mutex<Vec<Job>>>,
    wake: Sender<()>,
    info_jobs: Sender<(Vec<PathBuf>, u64)>,
    pub results: Receiver<Done>,
    result_tx: Sender<Done>,
    pub generation: Arc<AtomicU64>,
    ctx: egui::Context,
}

impl Loader {
    pub fn new(ctx: &egui::Context) -> Loader {
        let (result_tx, results) = channel();
        let (wake, wake_rx) = channel::<()>();
        let jobs: Arc<Mutex<Vec<Job>>> = Arc::new(Mutex::new(Vec::new()));
        let wake_rx = Arc::new(Mutex::new(wake_rx));
        let generation = Arc::new(AtomicU64::new(0));
        let workers = std::thread::available_parallelism().map(|n| n.get().clamp(2, 6)).unwrap_or(3);
        for _ in 0..workers {
            let jobs = jobs.clone();
            let wake_rx = wake_rx.clone();
            let tx = result_tx.clone();
            let generation = generation.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || loop {
                let job = {
                    let mut q = jobs.lock().unwrap();
                    q.pop()
                };
                let Some(job) = job else {
                    if wake_rx.lock().unwrap().recv().is_err() {
                        return;
                    }
                    continue;
                };
                if job.generation != generation.load(Ordering::Relaxed) {
                    continue;
                }
                let result = decode::decode_thumb(&job.path, job.w, job.h);
                let _ = tx.send(Done::Thumb { path: job.path, kind: job.kind, generation: job.generation, result });
                ctx.request_repaint();
            });
        }
        let (info_jobs, info_rx) = channel::<(Vec<PathBuf>, u64)>();
        let info_context = ctx.clone();
        let info_generation = generation.clone();
        let info_results = result_tx.clone();
        std::thread::spawn(move || {
            while let Ok((paths, generation)) = info_rx.recv() {
                for path in paths {
                    if generation != info_generation.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(props) = decode::image_properties(&path) {
                        if info_results.send(Done::Info { path, generation, props }).is_err() {
                            return;
                        }
                        info_context.request_repaint();
                    }
                }
            }
        });
        Loader { jobs, wake, info_jobs, results, result_tx, generation, ctx: ctx.clone() }
    }

    pub fn new_generation(&self) -> u64 {
        self.jobs.lock().unwrap().clear();
        self.generation.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn request_thumb(&self, path: PathBuf, kind: ThumbKind, w: u32, h: u32) {
        let generation = self.generation.load(Ordering::Relaxed);
        self.jobs.lock().unwrap().push(Job { path, kind, w, h, generation });
        let _ = self.wake.send(());
    }

    pub fn request_info(&self, paths: Vec<PathBuf>) {
        if !paths.is_empty() {
            let generation = self.generation.load(Ordering::Relaxed);
            let _ = self.info_jobs.send((paths, generation));
        }
    }

    pub fn request_full(&self, path: PathBuf, ticket: u64) {
        let tx = self.result_tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let t = Instant::now();
            let result = decode::decode_full(&path);
            let _ = tx.send(Done::Full { path, ticket, result, secs: t.elapsed().as_secs_f32() });
            ctx.request_repaint();
        });
    }
}
