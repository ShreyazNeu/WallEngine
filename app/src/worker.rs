//! A monitor owns one cancellable renderer worker while active.
use super::*;
pub(super) enum Notice {
    Ready(bool),
    Stopped,
}

pub(super) struct Job {
    pub(super) cancel: Arc<AtomicBool>,
    hold: Arc<AtomicBool>,
    pub(super) still: Arc<std::sync::OnceLock<PathBuf>>,
    timer: Option<Arc<FrameTimer>>,
    worker: thread::JoinHandle<std::result::Result<Playback, wallengine_renderers::Failure>>,
    pub(super) notices: mpsc::Receiver<Notice>,
    pub(super) startup: Option<Instant>,
}
impl Job {
    pub(super) fn start(
        opts: &Options,
        monitor: &Monitor,
        parent: isize,
        start: Playback,
        poster: Option<PathBuf>,
        wake: desktop::Wake,
    ) -> Result<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        let request = cancel.clone();
        let hold = Arc::new(AtomicBool::new(false));
        let requested_hold = hold.clone();
        let still = Arc::new(std::sync::OnceLock::<PathBuf>::new());
        let capture = still.clone();
        let timer = opts.shader.then(FrameTimer::new).transpose()?.map(Arc::new);
        let worker_timer = timer.clone();
        let bounds = monitor.bounds;
        let cache = opts.cache.clone();
        let source = Source {
            parent,
            adapter: opts.adapter.clone(),
            path: opts.file.clone(),
            fit: opts.fit,
            allow_software: opts.software,
            fps: opts.fps,
            scale: opts.scale,
            poster,
        };
        let (tx, notices) = mpsc::channel();
        let launch = Instant::now();
        let worker = thread::spawn(move || {
            let notify = |notice| {
                let _ = tx.send(notice);
                wake.signal();
            };
            let result = (|| -> std::result::Result<Playback, wallengine_renderers::Failure> {
                if let Some(timer) = worker_timer {
                    let mut p = shader::Shader::resume(
                        shader::Source {
                            parent,
                            bounds,
                            scale: source.scale,
                            cache,
                        },
                        start,
                    )?;
                    let mut clock = None;
                    let mut slot = 0;
                    let mut skipped = 0;
                    while !request.load(Ordering::Acquire) {
                        p.frame()?;
                        if clock.is_none() {
                            info!(
                                latency_ms = launch.elapsed().as_millis() as u64,
                                "first shader frames ready"
                            );
                            notify(Notice::Ready(false));
                        }
                        let epoch = *clock.get_or_insert_with(Instant::now);
                        let (due, next) = next_tick(epoch.elapsed(), source.fps);
                        skipped += next.saturating_sub(slot + 1);
                        slot = next;
                        if !timer.wait(due.saturating_sub(epoch.elapsed()))? {
                            break;
                        }
                    }
                    let saved = p.pause()?;
                    info!(
                        skipped,
                        targets = shader::live_targets(),
                        "shader outputs released"
                    );
                    return Ok(saved);
                }
                let generate = source.poster.is_some();
                let mut p = Video::resume(source, start.seconds)?;
                p.resize(bounds.width as u32, bounds.height as u32)?;
                let mut ready = false;
                let mut paused = false;
                while !request.load(Ordering::Acquire) {
                    if p.frame()? && !ready {
                        ready = true;
                        notify(Notice::Ready(generate));
                    }
                    let desired = requested_hold.load(Ordering::Acquire);
                    if ready && paused != desired {
                        p.set_paused(desired)?;
                        paused = desired;
                        if paused {
                            info!("video held");
                        } else {
                            info!("video resumed");
                        }
                    }
                    thread::park();
                }
                if !ready {
                    p.destroy();
                    return Ok(start);
                }
                if paused
                    && let Some(path) = capture.get()
                    && let Err(err) = p.snapshot(path)
                {
                    let _ = fs::remove_file(path);
                    tracing::warn!(%err, "keeping existing static preview");
                }
                Ok(Playback {
                    seconds: p.pause()?,
                    frame: 0,
                })
            })();
            notify(Notice::Stopped);
            result
        });
        Ok(Self {
            cancel,
            hold,
            still,
            timer,
            worker,
            notices,
            startup: Some(launch + Duration::from_secs(15)),
        })
    }
    pub(super) fn set_hold(&self, hold: bool) {
        if self.hold.swap(hold, Ordering::AcqRel) != hold {
            self.worker.thread().unpark();
        }
    }
    pub(super) fn cancel(&self) {
        if self.cancel.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Some(timer) = &self.timer
            && let Err(err) = timer.stop()
        {
            error!(%err,"timer cancellation failed");
        }
        self.worker.thread().unpark();
    }
    pub(super) fn join(self) -> Result<Playback> {
        self.worker
            .join()
            .map_err(|_| "renderer worker panicked")?
            .map_err(|e| e.to_string().into())
    }
}
