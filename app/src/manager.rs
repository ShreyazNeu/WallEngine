use super::*;
use std::process::{Child, Command};
use wallengine_core::config::{Action, Activity, Snapshot};
use wallengine_platform_win::control;

pub(super) struct Manager {
    pub config: Config,
    pub check: bool,
    pub retired: Vec<PathBuf>,
    root: PathBuf,
    mail: Option<mpsc::Receiver<control::Mail>>,
    child: Option<Child>,
    revision: u64,
    // Keep the last selection across rapid Apply requests until a first frame.
    previous: Option<Config>,
}
impl Manager {
    pub fn notify_status(&mut self) {
        if let Some(child) = &mut self.child {
            match child.try_wait() {
                Ok(None) => control::signal_status(child.id()),
                Ok(Some(_)) => self.child = None,
                Err(e) => tracing::warn!(%e, "manager status unavailable"),
            }
        }
    }
    pub fn new(
        root: PathBuf,
        config: Config,
        desktop: &mut Desktop,
        enabled: bool,
        check: bool,
    ) -> Result<Self> {
        let mail = if enabled {
            desktop.add_tray()?;
            Some(control::listen(desktop.wake(), check)?)
        } else {
            None
        };
        Ok(Self {
            config,
            root,
            mail,
            check,
            child: None,
            revision: 1,
            previous: None,
            retired: Vec::new(),
        })
    }
    pub fn video_ready(&mut self) {
        self.previous = None;
    }
    pub fn restore_selection(&mut self) -> Result<()> {
        if let Some(old) = self.previous.take() {
            // Preserve unrelated changes such as startup and display preferences.
            self.config.video = old.video;
            self.config.preview = old.preview;
            self.config.project = old.project;
            control::save(&self.root, &self.config)?;
            info!("restored previous wallpaper after video failed to start");
        }
        Ok(())
    }
    pub fn project(&self, key: &str, opts: &mut Options) -> Result<()> {
        let dir = self.root.join("library").join(key);
        let entry = wallengine_core::project::Entry::read(&dir)?;
        opts.supplied = Some(dir.join("preview.png"));
        opts.shader = entry.video.is_none();
        opts.file = entry.video.unwrap_or_default();
        opts.cache = opts.shader.then_some((dir, entry.textures));
        Ok(())
    }
    pub fn overrides(&self, wallpaper: &Wallpaper, desktop: &Desktop, check: bool) -> Result<()> {
        for m in desktop.displays() {
            if let Some(key) = self.config.projects.get(&m.id) {
                let path = self.root.join("library").join(key).join("preview.png");
                if check {
                    wallpaper.validate(&path)?
                } else {
                    wallpaper.apply_to(&path, Some(&m.id))?
                }
            }
        }
        Ok(())
    }
    pub fn open(&mut self) -> Result<()> {
        if let Some(child) = &mut self.child
            && child.try_wait()?.is_none()
        {
            control::manager_window(child.id(), false);
            return Ok(());
        }
        let mut cmd = Command::new(env::current_exe()?.with_file_name("WallEngine.exe"));
        cmd.arg("--manager");
        if self.check {
            cmd.arg("--manager-check");
        }
        self.child = Some(cmd.spawn()?);
        Ok(())
    }
    pub fn receive(
        &mut self,
        desktop: &Desktop,
        outputs: &BTreeMap<String, Output>,
        poster: &std::path::Path,
    ) -> Result<bool> {
        let Some(mail) = &self.mail else {
            return Ok(false);
        };
        let Ok((action, reply)) = mail.try_recv() else {
            return Ok(false);
        };
        let old = self.config.clone();
        let result = (|| -> Result<Snapshot> {
            match action {
                Action::Read => {}
                Action::Toggle => {
                    let mut g = desktop.global.get();
                    g.manual = !g.manual;
                    desktop.global.set(g);
                }
                Action::Open => self.open()?,
                Action::Apply { revision, config } => {
                    if revision != self.revision {
                        return Err("Settings changed. Refresh before applying.".into());
                    }
                    config.validate()?;
                    for key in config.project.iter().chain(config.projects.values()) {
                        let dir = self.root.join("library").join(key);
                        if !wallengine_core::project::Entry::read(&dir)?.ready(&dir) {
                            return Err("Reimport the missing project assets".into());
                        }
                    }
                    if config
                        .video
                        .iter()
                        .chain(&config.preview)
                        .any(|p| !p.is_file())
                    {
                        return Err("Media file unavailable".into());
                    }
                    if config.preview != old.preview && config.preview.is_some() {
                        return Err("Only the host can supply a preview".into());
                    }
                    let startup_changed = !self.check && old.autostart != config.autostart;
                    if startup_changed {
                        control::startup(config.autostart)?;
                    }
                    if let Err(err) = control::save(&self.root, &config) {
                        if startup_changed {
                            let _ = control::startup(old.autostart);
                        }
                        return Err(err);
                    }
                    if config.video.is_none() {
                        self.previous = None;
                    } else if config.video != old.video && self.previous.is_none() {
                        self.previous = Some(old.clone());
                    }
                    self.config = config;
                    self.revision += 1;
                    info!(revision = self.revision, "settings saved");
                }
            }
            Ok(Snapshot {
                config: self.config.clone(),
                monitors: desktop.displays().to_vec(),
                manual: desktop.global.get().manual,
                running: outputs
                    .iter()
                    .filter(|(_, o)| {
                        o.state == State::Active
                            && o.job.as_ref().is_some_and(|j| {
                                j.startup.is_none() && !j.cancel.load(Ordering::Acquire)
                            })
                    })
                    .map(|(k, _)| k.clone())
                    .collect(),
                activity: outputs
                    .values()
                    .filter_map(|out| {
                        let job = out.job.as_ref()?;
                        Some(if job.cancel.load(Ordering::Acquire) {
                            Activity::Releasing
                        } else if job.startup.is_some() {
                            Activity::Starting
                        } else if matches!(out.state, State::Hidden(_)) {
                            Activity::Held
                        } else {
                            Activity::Idle
                        })
                    })
                    .max()
                    .unwrap_or_default(),
                preview: (old.video == self.config.video && poster.is_file())
                    .then(|| poster.to_owned()),
                private_bytes: control::private_bytes(),
                revision: self.revision,
            })
        })();
        let _ = reply.send(result.map_err(|e| e.to_string()));
        Ok(old.video != self.config.video
            || old.preview != self.config.preview
            || old.project != self.config.project
            || old.projects != self.config.projects)
    }
}
impl Drop for Manager {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child
            && matches!(child.try_wait(), Ok(None))
        {
            control::manager_window(child.id(), true);
        }
    }
}
