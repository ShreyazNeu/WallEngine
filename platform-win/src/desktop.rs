use super::*;
use windows::Win32::{
    System::SystemInformation::{GetVersionExW, OSVERSIONINFOW},
    UI::Input::KeyboardAndMouse::*,
};
use windows::core::HSTRING;

pub fn startup(run: impl FnOnce() -> Result<()>) -> Result<()> {
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: sized writable buffer and PMv2, Windows 10+ aware manifest.
    let build = unsafe { GetVersionExW(&mut version) }
        .ok()
        .map(|_| version.dwBuildNumber);
    info!(?build, "Windows startup check");
    wallengine_core::start(build, run).inspect_err(|&message| {
        warning(message);
    })?
}

pub fn warning(message: &str) {
    // SAFETY: string storage is live for the synchronous call.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message),
            w!("WallEngine"),
            MB_ICONWARNING,
        );
    }
}

#[derive(Clone, Copy)]
pub struct Wake(isize);
impl Wake {
    pub fn signal(self) {
        // SAFETY: this posts a value-only notification. The host pumps messages
        // until the video worker has shut down.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.0 as _)), WM_APP, WPARAM(0), LPARAM(0));
        }
    }
}

pub enum Event {
    Worker,
    Settings,
    Policy,
    Toggle,
    Exit,
    Deadline,
    Layout,
}
pub struct Desktop {
    tray: Option<tray::Tray>,
    _watch: policy::Watch,
    pub global: std::cell::Cell<wallengine_core::pause::Global>,
    coverage: bool,
    offscreen: bool,
    fixture_pid: Option<u32>,
    surfaces: Surfaces,
    displays: Vec<Monitor>,
    listener: Window,
}

impl Desktop {
    pub fn new(coverage: bool, fixture_pid: Option<u32>, offscreen: bool) -> Result<Self> {
        let listener = hidden(0, 0)?;
        // SAFETY: the listener is owned by this thread and outlives the surfaces.
        unsafe {
            let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
            if taskbar == 0 {
                return Err("shell registration failed".into());
            }
            SetWindowSubclass(listener.0, Some(events), 1, taskbar as usize).ok()?;
            if !offscreen {
                for (id, key) in [(1, b'P'), (2, b'Q')] {
                    RegisterHotKey(
                        Some(listener.0),
                        id,
                        MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                        key as u32,
                    )?;
                }
            }
        }
        let (watch, global) = policy::Watch::start(listener.0, coverage, fixture_pid)?;
        Ok(Self {
            offscreen,
            tray: None,
            _watch: watch,
            global: std::cell::Cell::new(global),
            coverage,
            fixture_pid,
            surfaces: Surfaces::new(),
            // Attach hidden in surface(). The host gates visibility on a static fallback.
            displays: monitors()?,
            listener,
        })
    }
    pub fn add_tray(&mut self) -> Result<()> {
        if self.offscreen {
            return Ok(());
        }
        self.tray = Some(tray::Tray::new(self.listener.0)?);
        Ok(())
    }
    pub fn rebuild(&mut self) -> Result<()> {
        self.surfaces.clear();
        self.displays = monitors()?;
        if self.offscreen {
            return Ok(());
        }
        attach_desktop(&self.displays, &mut self.surfaces, self.listener.0, false)
    }
    pub fn displays(&self) -> &[Monitor] {
        &self.displays
    }
    pub fn covers(&self) -> Result<Vec<Option<wallengine_core::pause::Cover>>> {
        if self.coverage {
            policy::snapshot(&self.displays, self.fixture_pid)
        } else {
            Ok(vec![None; self.displays.len()])
        }
    }
    pub fn release(&mut self, id: &str) {
        if self.surfaces.remove(id).is_some() {
            info!(id, "deep pause surface released");
        }
    }
    pub fn surface(&mut self, monitor: &Monitor) -> Result<isize> {
        if self.offscreen && !self.surfaces.contains_key(&monitor.id) {
            let window = hidden(0, 0)?;
            // SAFETY: this diagnostic owns the hidden top-level window and never shows it.
            unsafe {
                SetWindowPos(
                    window.0,
                    None,
                    0,
                    0,
                    monitor.bounds.width,
                    monitor.bounds.height,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )?;
            }
            self.surfaces.insert(monitor.id.clone(), window);
        }
        if !self.surfaces.contains_key(&monitor.id) {
            attach_desktop(
                std::slice::from_ref(monitor),
                &mut self.surfaces,
                self.listener.0,
                false,
            )?;
        }
        Ok(self.surfaces[&monitor.id].0.0 as isize)
    }
    pub fn wake(&self) -> Wake {
        Wake(self.listener.0.0 as isize)
    }
    pub fn visible(&self, id: &str, show: bool, direct: bool) -> Result<()> {
        if self.offscreen {
            return Ok(());
        }
        // SAFETY: the host owns each surface. The worker has verified presentation or created a child.
        unsafe {
            let window = self.surfaces.get(id).ok_or("missing output")?;
            if !show {
                let _ = ShowWindow(window.0, SW_HIDE);
                return Ok(());
            }
            if direct {
                let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
                if !IsWindowVisible(window.0).as_bool() {
                    return Err("shader window stayed hidden".into());
                }
                return Ok(());
            }
            let output = GetWindow(window.0, GW_CHILD)?;
            let (mut frame, mut surface) = (RECT::default(), RECT::default());
            GetWindowRect(output, &mut frame)?;
            GetWindowRect(window.0, &mut surface)?;
            if frame != surface {
                return Err(
                    format!("video output {frame:?} does not cover surface {surface:?}").into(),
                );
            }
            let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
            if !IsWindowVisible(output).as_bool() {
                return Err("embedded video window stayed hidden".into());
            }
            info!(?frame, "verified native video window");
        }
        Ok(())
    }
    pub fn released(&self, id: &str) -> bool {
        // SAFETY: query only the native children belonging to our surfaces.
        self.surfaces
            .get(id)
            .is_none_or(|w| unsafe { GetWindow(w.0, GW_CHILD).is_err() })
    }
    pub fn deadline(&self, ms: u32) -> Result<()> {
        // SAFETY: the timer is bound to this listener and removed on destruction.
        unsafe {
            let _ = KillTimer(Some(self.listener.0), FINISH);
            if ms > 0 && SetTimer(Some(self.listener.0), FINISH, ms, None) == 0 {
                return Err("timer failed".into());
            }
        }
        Ok(())
    }
    pub fn wait(&self) -> Result<Event> {
        // SAFETY: dispatch initialized messages on the window-owning thread.
        unsafe {
            let mut msg = MSG::default();
            loop {
                if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                    return Err("message loop interrupted".into());
                }
                if msg.hwnd == self.listener.0 {
                    match msg.message {
                        WM_APP => return Ok(Event::Worker),
                        tray::INPUT => {
                            if let Some(tray) = &self.tray
                                && let Some(event) =
                                    tray.click(msg.lParam.0 as u32, self.global.get().manual)?
                            {
                                return Ok(event);
                            }
                        }
                        policy::POLICY => {
                            let mut g = self.global.get();
                            policy::signal(&mut g, msg.wParam, msg.lParam);
                            self.global.set(g);
                            return Ok(Event::Policy);
                        }
                        WM_HOTKEY => {
                            return Ok(if msg.wParam.0 == 1 {
                                Event::Toggle
                            } else {
                                Event::Exit
                            });
                        }
                        WM_TIMER => {
                            let timer = msg.wParam.0;
                            let _ = KillTimer(Some(msg.hwnd), timer);
                            if timer == FINISH {
                                return Ok(Event::Deadline);
                            }
                            if timer == REATTACH
                                && let Some(tray) = &self.tray
                            {
                                tray.install()?;
                            }
                            if timer == REATTACH
                                || !changes(&self.displays, &monitors()?).is_empty()
                            {
                                return Ok(Event::Layout);
                            }
                            return Ok(Event::Policy);
                        }
                        _ => {}
                    }
                }
                DispatchMessageW(&msg);
            }
        }
    }
}
