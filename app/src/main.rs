#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod manager;
mod preview;
use manager::Manager;
use std::time::Instant;
use std::{
    env, fs,
    time::{SystemTime, UNIX_EPOCH},
};
use std::{
    path::PathBuf,
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};
use tracing::{error, info};
use wallengine_core::config::{Action, Config, Display};
use wallengine_core::shader::{Playback, next_tick};
use wallengine_core::{layout::Fit, video::Renderer};
use wallengine_platform_win::control;
use wallengine_platform_win::wallpaper::Wallpaper;
use wallengine_platform_win::{
    Result,
    desktop::{self, Desktop, Event},
};
use wallengine_renderers::{Source, Video, shader};

#[derive(Clone)]
struct Options {
    file: PathBuf,
    shader: bool,
    cache: Option<(PathBuf, usize)>,
    scale: f32,
    fps: u32,
    stress: bool,
    fit: Fit,
    software: bool,
    exercise: bool,
    check: bool,
    smart_check: bool,
    fixture_pid: Option<u32>,
    measure: bool,
    supplied: Option<PathBuf>,
    adapter: Option<String>,
}
impl Options {
    fn parse(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<Self> {
        let input = PathBuf::from(
            args.next()
                .ok_or("expected a local MP4, MKV or WebM file")?,
        );
        let shader = input == std::path::Path::new("--shader");
        let file = std::path::absolute(input)?;
        let ext = file
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !shader
            && (!matches!(ext.as_str(), "mp4" | "webm" | "mkv")
                || !file.is_file()
                || file.to_string_lossy().starts_with(r"\\"))
        {
            return Err("expected a local MP4, MKV or WebM file".into());
        }
        let mut opts = Self {
            file,
            shader,
            cache: None,
            scale: 1.,
            fps: 30,
            stress: false,
            fit: Fit::Fill,
            software: false,
            exercise: false,
            check: false,
            smart_check: false,
            fixture_pid: None,
            measure: false,
            supplied: None,
            adapter: None,
        };
        for arg in args {
            match arg.to_str() {
                Some("--stress") if shader => {
                    opts.stress = true;
                    opts.exercise = true;
                    opts.check = true;
                }
                Some(s) if s.starts_with("--fps=") => {
                    opts.fps = s[6..].parse()?;
                    if !(1..=240).contains(&opts.fps) {
                        return Err("FPS must be between 1 and 240".into());
                    }
                }
                Some(s) if s.starts_with("--scale=") => {
                    opts.scale = s[8..].parse()?;
                    if !(opts.scale > 0. && opts.scale <= 1.) {
                        return Err("scale must be in (0,1]".into());
                    }
                }
                Some(s)
                    if shader
                        && (s.starts_with("--fit=")
                            || s.starts_with("--adapter=")
                            || s == "--allow-software") =>
                {
                    return Err("video option for shader".into());
                }
                Some("--allow-software") => opts.software = true,
                Some("--exercise") => opts.exercise = true,
                Some(s) if s.starts_with("--smart-check=") => {
                    let pid = s[14..].parse::<std::num::NonZeroU32>()?;
                    opts.fixture_pid = Some(pid.get());
                    opts.check = true;
                    opts.smart_check = true;
                }
                Some("--smart-check") => {
                    opts.check = true;
                    opts.smart_check = true;
                }
                Some("--check" | "--offscreen") => opts.check = true,
                Some(s) if s.starts_with("--adapter=") => {
                    let name = s[10..].trim();
                    if name.is_empty() || name.eq_ignore_ascii_case("help") {
                        return Err("expected a D3D11 adapter name".into());
                    }
                    opts.adapter = Some(name.to_owned());
                }
                Some("--measure") => {
                    opts.check = true;
                    opts.exercise = true;
                    opts.measure = true;
                }
                Some(s) if s.starts_with("--preview=") => {
                    let path = std::path::absolute(&s[10..])?;
                    if !path.is_file() || path.to_string_lossy().starts_with(r"\\") {
                        return Err("invalid local preview".into());
                    }
                    opts.supplied = Some(path);
                }
                Some("--fit=fit") => opts.fit = Fit::Fit,
                Some("--fit=fill") => opts.fit = Fit::Fill,
                Some("--fit=center") => opts.fit = Fit::Center,
                Some("--fit=stretch") => opts.fit = Fit::Stretch,
                _ => return Err(format!("unknown option {arg:?}").into()),
            }
        }
        if opts.smart_check && opts.exercise {
            return Err("smart-check cannot be combined with timed playback exercises".into());
        }
        if opts.measure && opts.stress {
            return Err("choose stress or measure".into());
        }
        Ok(opts)
    }
}

fn main() -> ExitCode {
    tracing_subscriber::fmt().without_time().init();
    match desktop::startup(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if env::args().nth(1).as_deref() == Some("--settings") {
                desktop::warning(&format!("Could not open WallEngine. {err}"));
            }
            error!(%err,"wallpaper stopped");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let root = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("missing LOCALAPPDATA")?)
        .join("WallEngine");
    let first = env::args().nth(1);
    if let Some(
        action @ ("--sync-startup"
        | "--remove-startup"
        | "--sync-startup-check"
        | "--remove-startup-check"),
    ) = first.as_deref()
    {
        let test = action.ends_with("-check");
        let profile = if test {
            root.join("installer-check")
        } else {
            root
        };
        let enable = action.starts_with("--sync") && control::load(&profile)?.autostart;
        return control::registration(enable, test);
    }
    let check = first.as_deref() == Some("--manager-check");
    let startup = first.as_deref() == Some("--startup")
        || (check && env::args().nth(2).as_deref() == Some("--startup"));
    let resume = matches!(
        first.as_deref(),
        None | Some("--settings" | "--startup" | "--manager-check")
    );
    let open = first.as_deref() == Some("--settings")
        || (check && !startup && env::args().any(|s| s == "--settings"));
    let root = if check {
        root.join("manager-check")
    } else {
        root
    };
    let wallpaper = match Wallpaper::open(&root) {
        Ok(w) => w,
        Err(e)
            if resume
                && e.downcast_ref::<std::io::Error>()
                    .and_then(|e| e.raw_os_error())
                    == Some(32) =>
        {
            control::call(if open { Action::Open } else { Action::Read }, check).map_err(|error| {
                if error == "Incompatible settings client" {
                    "An older version is running. Exit it from the tray or press Ctrl+Alt+Q, then reopen WallEngine.exe.".to_owned()
                } else { error }
            })?;
            info!("existing host acknowledged");
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    if first.as_deref() == Some("--restore") {
        return wallpaper.restore();
    }
    let mut opts = if resume {
        Options::parse(["--shader".into()].into_iter())?
    } else {
        Options::parse(env::args_os().skip(1))?
    };
    let enabled = !opts.check;
    opts.check |= check;
    let mut cfg = if enabled {
        control::load(&root)?
    } else {
        Config::default()
    };
    if !resume {
        cfg.project = None;
        cfg.projects.clear();
        cfg.video = (!opts.shader).then(|| opts.file.clone());
        cfg.preview = opts.supplied.clone();
        cfg.software = opts.software;
        cfg.adapter = opts.adapter.clone();
        cfg.defaults = Display {
            enabled: true,
            fit: opts.fit,
            fps: opts.fps,
            scale: opts.scale,
        };
    }
    cfg.validate()?;
    if startup && (!cfg.autostart || !wallpaper.can_resume()?) {
        return Ok(());
    }
    if resume && cfg.video.as_ref().is_some_and(|p| !p.is_file()) {
        if startup {
            return Err("Saved video unavailable".into());
        }
        info!("saved video unavailable, opening Aurora");
        cfg.video = None;
        cfg.preview = None;
    }
    if resume && cfg.preview.as_ref().is_some_and(|p| !p.is_file()) {
        cfg.preview = None;
    }
    let mut desktop = Desktop::new(
        !opts.check || opts.smart_check,
        opts.fixture_pid,
        opts.check && env::args().any(|s| s == "--offscreen"),
    )?;
    let mut manager = Manager::new(root.clone(), cfg, &mut desktop, enabled, check)?;
    if enabled && !startup {
        control::save(&root, &manager.config)?;
        if !check {
            control::startup(manager.config.autostart)?;
        }
    }
    if open {
        manager.open()?;
    }
    loop {
        opts.shader = manager.config.video.is_none();
        opts.file = manager.config.video.clone().unwrap_or_default();
        opts.supplied = manager.config.preview.clone();
        opts.cache = None;
        if let Some(key) = &manager.config.project {
            manager.project(key, &mut opts)?;
        }
        if !opts.shader
            && opts.supplied.is_none()
            && (!opts.check || manager.check)
            && let Some(path) = preview::cached(&root, &opts.file)
            && wallpaper.validate(&path).is_ok()
        {
            info!("reusing video preview");
            opts.supplied = Some(path);
        }
        let restart = play_selection(&opts, &root, &wallpaper, &mut desktop, &mut manager)?;
        if !restart {
            return Ok(());
        }
        // Cleanup pumps messages and can consume a queued IPC wake while joining.
        desktop.wake().signal();
    }
}

fn play_selection(
    opts: &Options,
    root: &std::path::Path,
    wallpaper: &Wallpaper,
    desktop: &mut Desktop,
    manager: &mut Manager,
) -> Result<bool> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let mut poster = root.join(format!("preview-{stamp}.png"));

    if let Some(source) = &opts.supplied {
        let ext = source
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "jpg" | "jpeg" | "png") {
            return Err("expected PNG or JPEG preview".into());
        }
        poster.set_extension(ext);
        fs::copy(source, &poster)?;
    } else if opts.shader {
        fs::write(&poster, shader::PREVIEW)?;
    } else {
        poster.set_extension("jpg");
    }
    let mut restart = false;
    session(opts, &poster, wallpaper, desktop, manager, &mut restart)?;
    if opts.check {
        let _ = fs::remove_file(poster);
    } else {
        // A selection change is not an exit. The journal carries the original
        // picture through the switch, even when the next decoder fails.
        if !restart {
            wallpaper.restore()?;
        } else {
            info!("retaining preview across selection change");
        }
        manager.retired.push(poster);
        wallpaper.prune_previews(&mut manager.retired)?;
    }
    Ok(restart)
}

use std::{collections::BTreeMap, time::Duration};
use wallengine_core::{layout::Monitor, pause::State};
use wallengine_platform_win::{pacing::FrameTimer, policy};

mod worker;
use worker::{Job, Notice};

#[derive(Default)]
struct Output {
    state: State,
    position: Playback,
    job: Option<Job>,
    shader: bool,
}

fn session(
    opts: &Options,
    poster: &std::path::Path,
    wallpaper: &Wallpaper,
    desktop: &mut Desktop,
    manager: &mut Manager,
    restart: &mut bool,
) -> Result<()> {
    let started = Instant::now();
    let mut outputs = BTreeMap::<String, Output>::new();
    let mut needs_preview = !opts.shader && opts.supplied.is_none();
    // Start hidden workers before the synchronous Windows wallpaper update.
    // Never reveal a surface until its fallback has been installed.
    let mut prepare = Some(|desktop: &Desktop, manager: &Manager| -> Result<()> {
        if opts.shader || opts.supplied.is_some() {
            if opts.check {
                wallpaper.validate(poster)?;
            } else {
                wallpaper.apply(poster)?;
            }
        }
        manager.overrides(wallpaper, desktop, opts.check)
    });
    let mut generating = None::<String>;
    let mut eco = false;
    let mut layout = false;
    let mut cycles = 0;
    let mut still_number = 0u64;
    let mut due = None;
    let check_end = if manager.check {
        let seconds = if env::args().any(|s| s == "--offscreen") {
            10
        } else if env::args().any(|s| s == "--short") {
            30
        } else {
            120
        };
        Some(Instant::now() + Duration::from_secs(seconds))
    } else {
        opts.smart_check
            .then(|| Instant::now() + Duration::from_secs(16))
    };
    info!("Ctrl+Alt+P pauses or resumes. Ctrl+Alt+Q exits.");
    let result = (|| -> Result<()> {
        loop {
            let now = Instant::now();
            if opts.check
                && !opts.smart_check
                && !desktop.global.get().manual
                && desktop.global.get() != Default::default()
                && outputs.is_empty()
            {
                return Err("power or session state prevents this check".into());
            }
            if check_end.is_some_and(|d| now >= d) {
                return Ok(());
            }
            let mut global = desktop.global.get();
            let mut status_changed = false;
            if due.is_some_and(|d| now >= d) {
                due = None;
                if global.manual {
                    global.manual = false;
                    cycles += 1;
                } else if opts.exercise && cycles < if opts.stress { 20 } else { 1 } {
                    global.manual = true;
                } else {
                    return Ok(());
                }
                desktop.global.set(global);
            }
            // Drain completion notices before destroying any borrowed HWND.
            for (id, out) in &mut outputs {
                while let Some(job) = &mut out.job {
                    match job.notices.try_recv() {
                        Ok(Notice::Ready(generated)) => {
                            status_changed = true;
                            if generated {
                                if opts.check {
                                    wallpaper.validate(poster)?;
                                } else {
                                    wallpaper.apply(poster)?;
                                }
                                manager.overrides(wallpaper, desktop, opts.check)?;
                                needs_preview = false;
                                if (!opts.check || manager.check)
                                    && let Some(root) = poster.parent()
                                    && let Err(err) = preview::remember(root, &opts.file, poster)
                                {
                                    tracing::warn!(%err, "preview cache unavailable");
                                }
                                generating = None;
                            }
                            job.startup = None;
                            if !out.shader
                                && !job.cancel.load(Ordering::Acquire)
                                && manager.config.selection(id).is_none()
                            {
                                manager.video_ready();
                            }
                            if !job.cancel.load(Ordering::Acquire)
                                && !layout
                                && out.state == State::Active
                            {
                                desktop.visible(id, true, out.shader)?;
                                if out.shader {
                                    info!(id, "live shader visible");
                                } else {
                                    info!(
                                        id,
                                        elapsed_ms = started.elapsed().as_millis() as u64,
                                        "live video visible"
                                    );
                                }
                            }
                        }
                        Ok(Notice::Stopped) | Err(mpsc::TryRecvError::Disconnected) => {
                            status_changed = true;
                            let job = out.job.take().ok_or("missing job")?;
                            let still = job.still.get().cloned();
                            let opening_video = !out.shader
                                && job.startup.is_some()
                                && manager.config.selection(id).is_none();
                            out.position = match job.join() {
                                Err(err) if opening_video => {
                                    manager.restore_selection()?;
                                    return Err(err);
                                }
                                result => result?,
                            };
                            if let Some(path) = still.filter(|p| p.is_file()) {
                                if !layout
                                    && global == Default::default()
                                    && out.state == State::Deep
                                    && let Err(err) = wallpaper.refresh_owned(&path, id)
                                {
                                    tracing::warn!(%err, "could not refresh paused frame");
                                }
                                manager.retired.push(path);
                                wallpaper.prune_previews(&mut manager.retired)?;
                            }
                            if generating.as_ref() == Some(id) {
                                generating = None;
                            }
                            if !desktop.released(id) {
                                return Err("output window retained after shutdown".into());
                            }
                            info!(
                                id,
                                position = out.position.seconds,
                                "player destroyed and output windows released"
                            );
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                    }
                }
            }
            if layout && outputs.values().all(|out| out.job.is_none()) {
                desktop.rebuild()?;
                manager.overrides(wallpaper, desktop, opts.check)?;
                layout = false;
            }
            let covers = if layout || global != Default::default() {
                vec![None; desktop.displays().len()]
            } else {
                desktop.covers()?
            };
            let mut deadline = check_end;
            let mut ready = true;
            let mut any_active = false;
            for (monitor, cover) in desktop.displays().to_vec().into_iter().zip(covers) {
                let id = &monitor.id;
                let out = outputs.entry(id.clone()).or_default();
                let settings = manager.config.display(id);
                let state = if settings.enabled {
                    out.state.update(global, cover, now)
                } else {
                    State::Deep
                };
                let expired = matches!(out.state, State::Hidden(t) if t <= now)
                    && state == State::Deep
                    && global == Default::default()
                    && cover.is_some()
                    && settings.enabled;
                if state != out.state {
                    status_changed = true;
                    info!(id, ?state, ?global, ?cover, "pause policy");
                    out.state = state;
                }
                if let State::Hidden(t) = state {
                    earliest(&mut deadline, t);
                }
                if !layout
                    && !out.shader
                    && let Some(job) = &out.job
                    && job.startup.is_none()
                    && !job.cancel.load(Ordering::Acquire)
                {
                    if state.hold_video(global, cover) {
                        job.set_hold(true);
                        continue;
                    }
                    if state == State::Active {
                        job.set_hold(false);
                    }
                }
                if layout || state != State::Active {
                    if let Some(job) = &out.job {
                        if !job.cancel.load(Ordering::Acquire) {
                            if !layout {
                                desktop.visible(id, false, out.shader)?;
                                // Only a long, uninterrupted coverage pause needs a still.
                                // Never capture on lock, power, manual pause or shutdown.
                                if expired && !out.shader && !opts.check {
                                    let stamp =
                                        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
                                    still_number += 1;
                                    let path = poster
                                        .with_file_name(format!("held-{stamp}-{still_number}.jpg"));
                                    let _ = job.still.set(path);
                                }
                            }
                            job.cancel();
                        }
                        ready = false;
                    } else if state == State::Deep {
                        desktop.release(id);
                    }
                    continue;
                }
                any_active = true;
                if eco {
                    policy::eco(false)?;
                    eco = false;
                }
                if out.job.is_none() {
                    let mut active = opts.clone();
                    if let Some(key) = manager.config.projects.get(id) {
                        manager.project(key, &mut active)?;
                    }
                    out.shader = active.shader;
                    let generate =
                        needs_preview && generating.is_none() && active.supplied.is_none();
                    if generate {
                        generating = Some(id.clone());
                    }
                    let parent = desktop.surface(&monitor)?;

                    active.fit = settings.fit;
                    active.fps = settings.fps;
                    active.scale = settings.scale;
                    active.adapter = manager.config.adapter.clone();
                    active.software = manager.config.software;
                    out.job = Some(Job::start(
                        &active,
                        &monitor,
                        parent,
                        out.position,
                        generate.then(|| poster.to_owned()),
                        desktop.wake(),
                    )?);
                    status_changed = true;
                }
                if let Some(job) = &out.job {
                    if let Some(t) = job.startup {
                        if t <= now {
                            if !out.shader && manager.config.selection(id).is_none() {
                                manager.restore_selection()?;
                            }
                            return Err("first frame timed out".into());
                        }
                        earliest(&mut deadline, t);
                        ready = false;
                    }
                    ready &= !job.cancel.load(Ordering::Acquire);
                }
            }
            if status_changed {
                manager.notify_status();
            }
            if let Some(apply) = prepare.take() {
                apply(desktop, manager)?;
            }
            if !layout && !any_active && ready && !eco {
                if shader::live_targets() != 0 {
                    return Err("shader target leak".into());
                }
                policy::eco(true)?;
                eco = true;
                info!(
                    position = outputs
                        .values()
                        .next()
                        .map_or(0., |out| out.position.seconds),
                    "paused"
                );
            }
            if ready && !layout && due.is_none() && !opts.smart_check && !manager.check {
                let ms = if global.manual && opts.exercise {
                    if opts.stress {
                        100
                    } else if opts.measure {
                        94000
                    } else {
                        2000
                    }
                } else if !any_active {
                    0
                } else if opts.stress {
                    200
                } else if opts.measure {
                    66000
                } else if opts.exercise {
                    if cycles == 0 { 5200 } else { 2500 }
                } else if opts.check {
                    1800
                } else {
                    0
                };
                if ms > 0 {
                    due = Some(Instant::now() + Duration::from_millis(ms));
                }
            }
            if let Some(t) = due {
                earliest(&mut deadline, t);
            }
            let ms = deadline.map_or(0, |d| {
                d.saturating_duration_since(Instant::now())
                    .as_millis()
                    .clamp(1, u32::MAX as u128) as u32
            });
            desktop.deadline(ms)?;
            match desktop.wait()? {
                Event::Exit => return Ok(()),
                Event::Layout => layout = true,
                Event::Toggle => {
                    global.manual = !global.manual;
                    desktop.global.set(global);
                    due = None;
                }
                Event::Settings => {
                    if let Err(e) = manager.open() {
                        error!(%e,"manager launch failed");
                    }
                }
                Event::Worker => {
                    let before = manager.config.clone();
                    if manager.receive(desktop, &outputs, poster)? {
                        *restart = true;
                        return Ok(());
                    }
                    for (id, out) in &outputs {
                        if let Some(job) = &out.job
                            && (before.display(id) != manager.config.display(id)
                                || before.software != manager.config.software
                                || before.adapter != manager.config.adapter)
                        {
                            desktop.visible(id, false, out.shader)?;
                            job.cancel();
                        }
                    }
                }
                Event::Deadline | Event::Policy => {}
            }
        }
    })();
    // Keep pumping window messages until every mpv child has unwound, even on error.
    let mut cleanup = Ok(());
    for (id, out) in &outputs {
        if let Some(job) = &out.job {
            let _ = desktop.visible(id, false, out.shader);
            job.cancel();
        }
    }
    for (id, out) in outputs {
        if let Some(job) = out.job {
            loop {
                match job.notices.try_recv() {
                    Ok(Notice::Stopped) | Err(mpsc::TryRecvError::Disconnected) => break,
                    Ok(Notice::Ready(_)) => continue,
                    Err(mpsc::TryRecvError::Empty) => {
                        desktop.wait()?;
                    }
                }
            }
            if let Some(path) = job.still.get() {
                manager.retired.push(path.clone());
            }
            match job.join() {
                Ok(pos) => info!(
                    id,
                    position = pos.seconds,
                    "player destroyed and output windows released"
                ),
                Err(err) => cleanup = Err(err),
            }
            if !desktop.released(&id) {
                cleanup = Err("output retained".into());
            }
        }
    }
    if eco {
        policy::eco(false)?;
    }
    // Attachment or device creation failed before the first message wait.
    if let Some(apply) = prepare {
        apply(desktop, manager)?;
    }
    result.and(cleanup)
}
fn earliest(deadline: &mut Option<Instant>, candidate: Instant) {
    *deadline = Some(deadline.map_or(candidate, |d| d.min(candidate)));
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_options() {
        let parse = |arg: &str| Options::parse(["--shader".into(), arg.into()].into_iter());
        assert_eq!(parse("--scale=0.5").unwrap().scale, 0.5);
        assert_eq!(parse("--fps=24").unwrap().fps, 24);
        assert_eq!(parse("--smart-check").unwrap().fps, 30);
        assert!(parse("--smart-check").unwrap().check);
        for bad in [
            "--fps=0",
            "--fps=241",
            "--fps=29.5",
            "--scale=NaN",
            "--scale=0",
            "--scale=2",
            "--adapter=NVIDIA",
            "--allow-software",
            "--fit=fit",
        ] {
            assert!(parse(bad).is_err());
        }
        let stress = parse("--stress").unwrap();
        assert!(stress.shader && stress.check && stress.exercise);
    }
    #[test]
    fn adapter_is_opt_in_and_never_enables_software_or_wallpaper_writes_in_measurement() {
        let file = env::temp_dir().join(format!("wallengine-args-{}.mp4", std::process::id()));
        fs::File::create_new(&file).unwrap();
        let parse = |flag: &str| {
            Options::parse(
                [
                    file.clone().into_os_string(),
                    "--measure".into(),
                    flag.into(),
                ]
                .into_iter(),
            )
        };
        let default = parse("--fit=fill").unwrap();
        let nvidia = parse("--adapter=NVIDIA").unwrap();
        let invalid = parse("--adapter=  ");
        fs::remove_file(file).unwrap();
        assert_eq!(default.adapter, None);
        assert_eq!(nvidia.adapter.as_deref(), Some("NVIDIA"));
        assert!(nvidia.check && !nvidia.software);
        assert!(invalid.is_err());
    }
}
