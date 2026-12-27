//! libmpv playback for native Windows child surfaces.
mod mpv;
#[cfg(feature = "profile")]
mod profile;
use mpv::Client;
use std::{error::Error, path::PathBuf};
use tracing::info;
use wallengine_core::{
    layout::Fit,
    video::{Decoder, Renderer},
};

// Stable event IDs in libmpv client.h, API 2.7.
const NONE: i32 = 0;
const SHUTDOWN: i32 = 1;
const END_FILE: i32 = 7;
const VIDEO_RECONFIG: i32 = 17;
const PLAYBACK_RESTART: i32 = 21;
const QUEUE_OVERFLOW: i32 = 24;

pub type Failure = Box<dyn Error + Send + Sync>;
type Result<T> = std::result::Result<T, Failure>;

#[derive(Clone)]
pub struct Source {
    pub adapter: Option<String>,
    pub path: PathBuf,
    pub poster: Option<PathBuf>,
    pub parent: isize,
    pub fit: Fit,
    pub fps: u32,
    pub scale: f32,
    pub allow_software: bool,
}

pub struct Video {
    client: Client,
    source: Source,
    ready: bool,
}

impl Video {
    /// Only the renderer worker calls libmpv. Keep its last presented frame
    /// attached until the desktop is exposed or the host requests teardown.
    pub fn set_paused(&self, paused: bool) -> Result<()> {
        let value = if paused { "yes" } else { "no" };
        self.client.command(&["set", "pause", value])?;
        if self.client.get(c"pause").as_deref() != Some(value) {
            return Err("video pause state was not applied".into());
        }
        Ok(())
    }

    pub fn snapshot(&self, path: &std::path::Path) -> Result<()> {
        self.client.command(&[
            "screenshot-to-file",
            path.to_str().ok_or("invalid preview path")?,
            "video",
        ])
    }
    fn verify_filter(&self) -> Result<()> {
        let number = |key| self.client.get(key).and_then(|n| n.parse::<f64>().ok());
        let rate = number(c"estimated-vf-fps");
        if rate.is_some_and(|fps| fps > f64::from(self.source.fps) + 0.1) {
            return Err("video filter exceeded the requested FPS cap".into());
        }
        if self.source.scale < 1.0 {
            for (input, output) in [
                (c"video-params/w", c"video-out-params/w"),
                (c"video-params/h", c"video-out-params/h"),
            ] {
                let original = number(input).ok_or("missing source dimensions")?;
                let scaled = number(output).ok_or("missing output dimensions")?;
                // FFmpeg rounds down to an even dimension. Its decimal
                // parser can differ slightly from the f32 option at an edge.
                let expected = (original * f64::from(self.source.scale)).max(2.);
                if scaled > expected + 0.01 || scaled < expected - 2.01 {
                    return Err("video scaling filter unavailable".into());
                }
            }
        }
        Ok(())
    }
    fn decoder(&self) -> Result<()> {
        let active = self.client.get(c"hwdec-current");
        let mode = Decoder::check(active.as_deref(), self.source.allow_software)?;
        info!(?active,?mode,codec=?self.client.get(c"video-codec"),"decoder verified");
        Ok(())
    }
}
impl Renderer for Video {
    type Source = Source;
    type Position = f64;
    type Error = Failure;
    fn init(source: Source) -> Result<Self> {
        Self::resume(source, 0.0)
    }
    fn resume(source: Source, seconds: f64) -> Result<Self> {
        #[cfg(feature = "profile")]
        profile::snapshot("host", false);
        let client = Client::new()?;
        #[cfg(feature = "profile")]
        profile::snapshot("created", false);
        for (key, value) in [
            ("config", "no"),
            ("load-scripts", "no"),
            ("osc", "no"),
            // The host has no on-screen controls or interactive console.
            ("load-stats-overlay", "no"),
            ("load-osd-console", "no"),
            ("load-auto-profiles", "no"),
            ("osd-font-provider", "none"),
            ("osd-bar", "no"),
            ("ytdl", "no"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("input-cursor", "no"),
            ("audio", "no"),
            ("sub", "no"),
            ("autoload-files", "no"),
            ("access-references", "no"),
            ("demuxer", "lavf"),
            ("demuxer-lavf-o", "protocol_whitelist=file"),
            ("loop-file", "inf"),
            ("vo", "gpu"),
            ("gpu-api", "d3d11"),
            ("gpu-context", "d3d11"),
            // Let the decoder keep its required references without a spare pool.
            ("hwdec-extra-frames", "0"),
            ("d3d11va-zero-copy", "yes"),
            ("vd-lavc-threads", "1"),
            ("swapchain-depth", "1"),
            ("gpu-dumb-mode", "yes"),
            ("scale", "bilinear"),
            ("dscale", "bilinear"),
            ("cscale", "bilinear"),
            ("dither-depth", "no"),
            (
                "hwdec",
                if source.scale < 1. {
                    "d3d11va-copy"
                } else {
                    "d3d11va"
                },
            ),
            (
                "hwdec-software-fallback",
                if source.allow_software { "yes" } else { "no" },
            ),
            // Convert the one-off poster on CPU to avoid retaining GPU screenshot targets.
            ("screenshot-sw", "yes"),
            (
                "screenshot-format",
                if source
                    .poster
                    .as_deref()
                    .and_then(std::path::Path::extension)
                    .is_some_and(|ext| ext == "png")
                {
                    "png"
                } else {
                    "jpg"
                },
            ),
            ("screenshot-jpeg-quality", "90"),
            ("osd-level", "0"),
            ("cache", "no"),
            ("demuxer-max-bytes", "1MiB"),
            ("demuxer-max-back-bytes", "0"),
            ("demuxer-readahead-secs", "0.2"),
        ] {
            client.option(key, value)?
        }
        // The fps filter passes hardware frames through while dropping excess
        // frames. Native scale avoids copy-back. Reduced scale explicitly uses
        // system memory because scale_d3d11 rejected the pinned decoder pool.
        let fps = source.fps;
        let mut graph = format!("fps=fps='if(gt(source_fps,0),min(source_fps,{fps}),{fps})'");
        if source.scale < 1. {
            let s = source.scale;
            graph.push_str(&format!(",scale=flags=fast_bilinear:width='max(2,trunc(iw*{s}/2)*2)':height='max(2,trunc(ih*{s}/2)*2)'"));
        }
        client.option("vf", &format!("lavfi=[{graph}]"))?;
        match source.fit {
            Fit::Fill => client.option("panscan", "1")?,
            Fit::Stretch => client.option("keepaspect", "no")?,
            Fit::Center => client.option("video-unscaled", "yes")?,
            Fit::Fit => {}
        }
        client.option("wid", &source.parent.to_string())?;
        if let Some(adapter) = &source.adapter {
            client.option("d3d11-adapter", adapter)?;
            info!(%adapter,"requested D3D11 adapter");
        }
        client.option("start", &format!("{seconds:.6}"))?;
        #[cfg(feature = "profile")]
        profile::configure(&client)?;
        client.initialize()?;
        #[cfg(feature = "profile")]
        profile::snapshot("initialized", false);
        client.command(&[
            "loadfile",
            source.path.to_str().ok_or("invalid video path")?,
        ])?;
        info!(seconds,fit=?source.fit,"video opened");
        Ok(Self {
            client,
            source,
            ready: false,
        })
    }
    fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        if width == 0 || height == 0 {
            return Err("empty output".into());
        }
        // mpv's embedded HWND follows its parent. The host reopens on topology changes.
        info!(width, height, "native video target");
        Ok(())
    }
    fn frame(&mut self) -> Result<bool> {
        let mut first = false;
        loop {
            match self.client.event() {
                NONE => return Ok(first),
                SHUTDOWN | END_FILE | QUEUE_OVERFLOW => {
                    return Err("mpv stopped, rejected media or lost events".into());
                }
                VIDEO_RECONFIG if self.ready => self.decoder()?,
                PLAYBACK_RESTART => {
                    self.decoder()?;
                    if self.client.get(c"vo-configured").as_deref() != Some("yes") {
                        return Err("video output not configured".into());
                    }
                    self.verify_filter()?;
                    if !self.ready {
                        #[cfg(feature = "profile")]
                        profile::snapshot("decoded", true);
                        if let Some(path) = &self.source.poster {
                            self.snapshot(path)?;
                        }
                        #[cfg(feature = "profile")]
                        profile::snapshot("ready", true);
                        info!(fps=?self.client.get(c"container-fps"),vo=?self.client.get(c"current-vo"),"first frame ready");
                        self.ready = true;
                        first = true;
                    } else {
                        info!("playback restarted");
                    }
                }
                _ => {}
            }
        }
    }
    fn pause(self) -> Result<f64> {
        let time = self
            .client
            .get(c"time-pos")
            .ok_or("no playback position")?
            .parse::<f64>()?;
        info!(time,dropped=?self.client.get(c"frame-drop-count"),fps=?self.client.get(c"estimated-vf-fps"),
            width=?self.client.get(c"video-out-params/w"),height=?self.client.get(c"video-out-params/h"),
            "saving playback position");
        #[cfg(feature = "profile")]
        profile::snapshot("playing", true);
        self.destroy();
        #[cfg(feature = "profile")]
        profile::snapshot("released", true);
        Ok(time)
    }
    fn destroy(self) {
        drop(self)
    }
}
pub mod shader;
