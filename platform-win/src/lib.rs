use std::collections::BTreeMap;
use wallengine_core::layout::{Monitor, Rect, changes};
use windows::core::BOOL;

use std::{error::Error, mem::size_of};
use tracing::info;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::SystemServices::{SS_CENTER, SS_CENTERIMAGE},
        UI::{
            HiDpi::*,
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;
pub mod desktop;
pub mod policy;
mod tray;
/// Only the settings UI references the full window icon.
pub fn manager_icon() -> &'static [u8; 128 * 128 * 4] {
    include_bytes!(concat!(env!("OUT_DIR"), "/logo.rgba"))
}
pub mod wallpaper;

const REFRESH: usize = 1;
const FINISH: usize = 2;
const REATTACH: usize = 3;

unsafe extern "system" fn events(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    // SAFETY: the listener stores the registered shell message ID. Children
    // borrow its HWND and are destroyed before it. No Rust references escape.
    unsafe {
        let listener = if GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CHILD.0 != 0 {
            HWND(data as *mut _)
        } else {
            hwnd
        };
        if listener == hwnd && matches!(msg, WM_POWERBROADCAST | WM_WTSSESSION_CHANGE) {
            policy::broadcast(hwnd, msg, wp, lp);
        }
        if listener == hwnd && msg == tray::CALLBACK {
            // Forward both synchronous and posted shell callbacks to the host loop.
            let _ = PostMessageW(Some(hwnd), tray::INPUT, wp, lp);
            return LRESULT(0);
        }
        let lost = msg == WM_DESTROY || (listener == hwnd && msg == data as u32);
        if lost
            || matches!(
                msg,
                WM_DISPLAYCHANGE
                    | WM_SETTINGCHANGE
                    | WM_DPICHANGED
                    | WM_DPICHANGED_AFTERPARENT
                    | WM_DEVICECHANGE
            )
        {
            let timer = if lost { REATTACH } else { REFRESH };
            if SetTimer(Some(listener), timer, 200, None) == 0 {
                PostQuitMessage(1);
            }
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

pub fn run_probe(simulate: bool) -> Result<()> {
    let listener = hidden(0, 0)?;
    let mut surfaces = Surfaces::new();
    let mut current = monitors()?;
    // SAFETY: this thread owns the listener, children and their message queue.
    // Window destruction cancels outstanding window timers, including on error.
    unsafe {
        let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
        if taskbar == 0 {
            return Err("shell notification registration failed".into());
        }
        SetWindowSubclass(listener.0, Some(events), 1, taskbar as usize).ok()?;
        if simulate {
            split_screen_check(&current, &mut surfaces, listener.0)?;
        }
        attach_desktop(&current, &mut surfaces, listener.0, true)?;
        if SetTimer(Some(listener.0), FINISH, 15000, None) == 0 {
            return Err("timer creation failed".into());
        }
        info!("attached for 15 seconds");
        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(windows::core::Error::from_thread().into()),
                0 => return Err("probe closed early".into()),
                _ => {}
            }
            if msg.hwnd != listener.0 || msg.message != WM_TIMER {
                DispatchMessageW(&msg);
                continue;
            }
            let timer = msg.wParam.0;
            KillTimer(Some(listener.0), timer)?;
            if timer == FINISH {
                attach_desktop(&current, &mut surfaces, listener.0, true)?;
                break;
            }
            let next = monitors()?;
            if timer == REATTACH {
                surfaces.clear();
            }
            reconcile(&current, &next, &mut surfaces, listener.0)?;
            current = next;
        }
        for (_, window) in surfaces {
            let hwnd = window.0;
            drop(window);
            if IsWindow(Some(hwnd)).as_bool() {
                return Err("surface cleanup failed".into());
            }
        }
        info!("all surfaces removed");
    }
    Ok(())
}

/// Exercise actual child creation and removal with synthetic layout data.
/// Never change a Windows display mode or DPI setting.
fn split_screen_check(real: &[Monitor], surfaces: &mut Surfaces, listener: HWND) -> Result<()> {
    let mut left = real.first().ok_or("no monitor for simulation")?.clone();
    let mut right = left.clone();
    left.id = "simulated-left".into();
    right.id = "simulated-right".into();
    left.bounds.width /= 2;
    right.bounds.x += left.bounds.width;
    right.bounds.width -= left.bounds.width;
    let pair = [left.clone(), right];
    info!("starting simulated display changes");
    reconcile(&[], &pair, surfaces, listener)?;
    let stable = surfaces[&left.id].0;
    let mut scaled = pair.clone();
    scaled[1].dpi = if scaled[1].dpi == 96 { 144 } else { 96 };
    reconcile(&pair, &scaled, surfaces, listener)?;
    reconcile(&scaled, std::slice::from_ref(&left), surfaces, listener)?;
    if surfaces.len() != 1 || surfaces[&left.id].0 != stable {
        return Err("unaffected surface was replaced".into());
    }
    reconcile(&[left], real, surfaces, listener)?;
    info!("simulated changes complete, restored actual layout");
    Ok(())
}

fn reconcile(
    current: &[Monitor],
    next: &[Monitor],
    surfaces: &mut Surfaces,
    listener: HWND,
) -> Result<()> {
    let changed = changes(current, next);
    info!(?changed, "display event");
    surfaces.retain(|id, _| !changed.contains(&id.as_str()));
    attach_desktop(next, surfaces, listener, true)
}
struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: these handles are created on this thread. Intentional teardown
        // must not signal a lost shell or trigger a fresh display change.
        unsafe {
            let _ = RemoveWindowSubclass(self.0, Some(events), 1);
            let _ = DestroyWindow(self.0);
        }
    }
}

fn hidden(x: i32, y: i32) -> Result<Window> {
    // SAFETY: the predefined STATIC class takes no initialization pointer.
    unsafe {
        Ok(Window(CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            PCWSTR::null(),
            WS_POPUP,
            x,
            y,
            1,
            1,
            None,
            None,
            None,
            None,
        )?))
    }
}

fn monitors() -> Result<Vec<Monitor>> {
    unsafe extern "system" fn collect(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: enumeration is synchronous. The caller lends this Vec exclusively until return.
        unsafe {
            (*(data.0 as *mut Vec<HMONITOR>)).push(h);
        }
        true.into()
    }
    let mut handles: Vec<HMONITOR> = Vec::new();
    let mut displays: Vec<Monitor> = Vec::new();
    // SAFETY: info and device have initialized sizes, and szDevice is a
    // terminated GDI adapter name after successful GetMonitorInfoW.
    unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(std::ptr::from_mut(&mut handles) as isize),
        )
        .ok()?;
        for h in handles {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            GetMonitorInfoW(h, &mut info.monitorInfo).ok()?;
            let r = info.monitorInfo.rcMonitor;
            let bounds = Rect {
                x: r.left,
                y: r.top,
                width: r.right - r.left,
                height: r.bottom - r.top,
            };
            if bounds.width <= 0 || bounds.height <= 0 {
                return Err("empty monitor bounds".into());
            }
            // Use a top-level PMv2 window because a child may inherit Progman's DPI.
            let sample = hidden(r.left, r.top)?;
            let dpi = GetDpiForWindow(sample.0);
            if dpi == 0 {
                return Err("monitor DPI unavailable".into());
            }
            let mut paths = Vec::new();
            let mut index = 0;
            loop {
                let mut device = DISPLAY_DEVICEW {
                    cb: size_of::<DISPLAY_DEVICEW>() as u32,
                    ..Default::default()
                };
                if !EnumDisplayDevicesW(
                    PCWSTR(info.szDevice.as_ptr()),
                    index,
                    &mut device,
                    EDD_GET_DEVICE_INTERFACE_NAME,
                )
                .as_bool()
                {
                    break;
                }
                index += 1;
                if !device.StateFlags.contains(DISPLAY_DEVICE_ACTIVE) {
                    continue;
                }
                let len = device
                    .DeviceID
                    .iter()
                    .position(|&x| x == 0)
                    .unwrap_or(device.DeviceID.len());
                if len > 0 {
                    paths.push(String::from_utf16(&device.DeviceID[..len])?);
                }
            }
            // Mirrored physical targets share one desktop rectangle.
            let id = paths
                .into_iter()
                .min()
                .ok_or("missing monitor interface path")?;
            if displays.iter().any(|m| m.id == id) {
                return Err("duplicate monitor interface path".into());
            }
            info!(%id,?bounds,dpi,"monitor");
            displays.push(Monitor { id, bounds, dpi });
        }
    }
    if displays.is_empty() {
        return Err("no active monitors".into());
    }
    Ok(displays)
}

type Surfaces = BTreeMap<String, Window>;

fn attach_desktop(
    displays: &[Monitor],
    surfaces: &mut Surfaces,
    listener: HWND,
    diagnostic: bool,
) -> Result<()> {
    // SAFETY: shell HWNDs are borrowed only. All buffers are sized locals and
    // class names are terminated literals. No shell-owned window is destroyed.
    unsafe {
        let shell = GetShellWindow();
        let progman = FindWindowW(w!("Progman"), PCWSTR::null())?;
        if shell != progman {
            return Err("unexpected desktop shell".into());
        }
        let mut pid = 0;
        GetWindowThreadProcessId(shell, Some(&mut pid));
        if pid == 0 {
            return Err("shell disappeared".into());
        }
        let child =
            |parent, class: PCWSTR| FindWindowExW(Some(parent), None, class, PCWSTR::null()).ok();
        let icons = child(shell, w!("SHELLDLL_DefView"));
        let worker = child(shell, w!("WorkerW"));
        let style = GetWindowLongW(shell, GWL_EXSTYLE) as u32;
        info!(?shell, pid, ?icons, ?worker, style, "desktop hierarchy");
        let icons = icons.ok_or("no desktop icon layer")?;
        if style & WS_EX_NOREDIRECTIONBITMAP.0 == 0 {
            return Err("unrecognized Progman layout".into());
        }
        if worker.is_none() {
            // Undocumented raised-desktop request. Never block indefinitely on Explorer.
            if SendMessageTimeoutW(
                shell,
                0x052c,
                WPARAM(0xd),
                LPARAM(1),
                SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                1000,
                None,
            )
            .0 == 0
            {
                return Err("Explorer did not acknowledge the worker request".into());
            }
        }
        let worker = child(shell, w!("WorkerW")).ok_or("missing wallpaper layer")?;
        info!(?worker, "wallpaper layer found");
        for layer in [icons, worker] {
            let mut owner = 0;
            GetWindowThreadProcessId(layer, Some(&mut owner));
            if owner != pid || GetParent(layer)? != shell {
                return Err("desktop hierarchy changed".into());
            }
        }

        for monitor in displays {
            if surfaces.contains_key(&monitor.id) {
                continue;
            }
            let Rect {
                x,
                y,
                width: cx,
                height: cy,
            } = monitor.bounds;
            let mut point = POINT { x, y };
            ScreenToClient(shell, &mut point).ok()?;
            // Create directly as a hidden child. No cross-process SetParent or visible top-level transition.
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                if diagnostic {
                    w!("WallEngine  /  desktop test")
                } else {
                    PCWSTR::null()
                },
                WS_CHILD
                    | WS_CLIPCHILDREN
                    | WS_DISABLED
                    | WINDOW_STYLE(SS_CENTER.0 | SS_CENTERIMAGE.0),
                point.x,
                point.y,
                cx,
                cy,
                Some(shell),
                None,
                None,
                None,
            )?;

            let window = Window(hwnd);
            SetWindowSubclass(hwnd, Some(events), 1, listener.0 as usize).ok()?;
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            if diagnostic {
                // The HWND spans the native monitor. Clip the diagnostic STATIC
                // control to its label so it cannot paint over the desktop.
                let dx = ((cx - 256) / 2).max(0);
                let dy = ((cy - 48) / 2).max(0);
                let region = CreateRectRgn(dx, dy, cx - dx, cy - dy);
                if region.0.is_null() {
                    return Err("marker region allocation failed".into());
                }
                if SetWindowRgn(hwnd, Some(region), false) == 0 {
                    let _ = DeleteObject(region.into());
                    return Err("marker region failed".into());
                }
                // Windows owns the region on success.
            }
            SetWindowPos(hwnd, Some(icons), point.x, point.y, cx, cy, SWP_NOACTIVATE)?;
            surfaces.insert(monitor.id.clone(), window);
        }
        let verify = || -> Result<()> {
            let mut sibling = GetWindow(icons, GW_HWNDNEXT)?;
            let mut expected: Vec<_> = surfaces.values().map(|w| w.0).collect();
            while let Some(index) = expected.iter().position(|h| *h == sibling) {
                expected.swap_remove(index);
                sibling = GetWindow(sibling, GW_HWNDNEXT)?;
            }
            if !expected.is_empty() || sibling != worker || GetShellWindow() != shell {
                return Err("unexpected window between icons and wallpaper".into());
            }
            for monitor in displays {
                let hwnd = surfaces[&monitor.id].0;
                let Rect {
                    x,
                    y,
                    width,
                    height,
                } = monitor.bounds;
                let mut rect = RECT::default();
                GetWindowRect(hwnd, &mut rect)?;
                let window_dpi = GetDpiForWindow(hwnd);
                info!(
                    ?hwnd,
                    ?rect,
                    window_dpi,
                    monitor_dpi = monitor.dpi,
                    "surface bounds"
                );
                if GetParent(hwnd)? != shell
                    || window_dpi == 0
                    || !AreDpiAwarenessContextsEqual(
                        GetWindowDpiAwarenessContext(hwnd),
                        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                    )
                    .as_bool()
                    || rect
                        != (RECT {
                            left: x,
                            top: y,
                            right: x + width,
                            bottom: y + height,
                        })
                {
                    return Err("unexpected monitor surface position, parent or DPI".into());
                }
            }
            Ok(())
        };
        verify()?;
        if !diagnostic {
            return Ok(());
        }
        for window in surfaces.values() {
            if !IsWindowVisible(window.0).as_bool() {
                let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
                if !IsWindowVisible(window.0).as_bool() {
                    return Err("surface not visible".into());
                }
            }
        }
        verify()?;
        info!(count = surfaces.len(), "verified desktop attachment");
        Ok(())
    }
}

#[test]
fn display_and_dpi_notifications_schedule_refresh() -> Result<()> {
    let listener = hidden(0, 0)?;
    // SAFETY: send only to our hidden window. The suggested DPI rectangle
    // remains live for the synchronous dispatch.
    unsafe {
        let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
        SetWindowSubclass(listener.0, Some(events), 1, taskbar as usize).ok()?;
        SendMessageW(
            listener.0,
            WM_DISPLAYCHANGE,
            Some(WPARAM(32)),
            Some(LPARAM((1440 << 16) | 2560)),
        );
        KillTimer(Some(listener.0), REFRESH)?;
        let rect = RECT {
            left: 0,
            top: 0,
            right: 100,
            bottom: 100,
        };
        SendMessageW(
            listener.0,
            WM_DPICHANGED,
            Some(WPARAM((144 << 16) | 144)),
            Some(LPARAM(std::ptr::from_ref(&rect) as isize)),
        );
        KillTimer(Some(listener.0), REFRESH)?;
    }
    Ok(())
}

#[test]
fn losing_a_parent_requests_reattachment_without_an_orphan() -> Result<()> {
    // SAFETY: both hidden STATIC windows belong to this test thread. No Explorer
    // handles are involved. Destruction of the parent also destroys its child.
    unsafe {
        let listener = hidden(0, 0)?;
        let hidden = |style, parent| {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                PCWSTR::null(),
                style,
                0,
                0,
                1,
                1,
                parent,
                None,
                None,
                None,
            )
        };

        let parent = Window(hidden(WS_POPUP, None)?);
        let child = hidden(WS_CHILD, Some(parent.0))?;
        SetWindowSubclass(child, Some(events), 1, listener.0.0 as usize).ok()?;
        drop(parent);
        assert!(!IsWindow(Some(child)).as_bool());
        assert!(KillTimer(Some(listener.0), REATTACH).is_ok());
    }
    Ok(())
}
pub mod control;
pub mod pacing;
