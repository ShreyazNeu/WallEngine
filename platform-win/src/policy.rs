use super::*;
use std::cell::Cell;
use wallengine_core::pause::{self, Cover, Global};
use windows::Win32::{
    Graphics::Dwm::*,
    System::{
        Power::*,
        RemoteDesktop::*,
        SystemServices::{GUID_CONSOLE_DISPLAY_STATE, GUID_POWER_SAVING_STATUS},
        Threading::*,
    },
    UI::Accessibility::*,
};

pub(crate) const POLICY: u32 = WM_APP + 1;
thread_local! {
    static LISTENER:Cell<HWND>=const{Cell::new(HWND(std::ptr::null_mut()))};
    static PENDING:Cell<bool>=const{Cell::new(false)};
}
unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != 0 || child != 0 || PENDING.get() {
        return;
    }
    // SAFETY: out-of-context callbacks run on the installing UI thread.
    // Window handles are borrowed and may disappear, so never dereference them.
    unsafe {
        if event == EVENT_OBJECT_LOCATIONCHANGE && GetAncestor(hwnd, GA_ROOT) != hwnd {
            return;
        }
        let target = LISTENER.get();
        if !target.is_invalid() && PostMessageW(Some(target), POLICY, WPARAM(0), LPARAM(0)).is_ok()
        {
            PENDING.set(true);
        }
    }
}

// The power-setting buffer is valid only during the synchronous window callback.
// Post scalar values so the message loop can act after the callback returns.
pub(crate) unsafe fn broadcast(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) {
    let code = wp.0 as u32;
    let (kind, on) = match (msg, code) {
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK | WTS_SESSION_UNLOCK) => {
            (1, code == WTS_SESSION_LOCK)
        }
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => (2, true),
        (
            WM_POWERBROADCAST,
            PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL,
        ) => (2, false),
        (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE) if lp.0 != 0 => {
            // SAFETY: Windows supplies a POWERBROADCAST_SETTING with trailing
            // bytes. Only read a DWORD for registered DWORD notifications.
            let (guid, value) = unsafe {
                let p = lp.0 as *const POWERBROADCAST_SETTING;
                if (*p).DataLength != 4 {
                    return;
                }
                (
                    (*p).PowerSetting,
                    std::ptr::addr_of!((*p).Data).cast::<u32>().read_unaligned(),
                )
            };
            if guid == GUID_CONSOLE_DISPLAY_STATE {
                (3, value == 0)
            } else if guid == GUID_POWER_SAVING_STATUS {
                (4, value != 0)
            } else {
                return;
            }
        }
        _ => return,
    };
    // SAFETY: only integers are posted to our listener.
    unsafe {
        let _ = PostMessageW(Some(hwnd), POLICY, WPARAM(kind), LPARAM(on as isize));
    }
}
pub(crate) fn signal(g: &mut Global, wp: WPARAM, lp: LPARAM) {
    let on = lp.0 != 0;
    match wp.0 {
        0 => PENDING.set(false),
        1 => g.locked = on,
        2 => g.sleeping = on,
        3 => g.display_off = on,
        4 => g.saver = on,
        _ => (),
    }
}

pub(crate) struct Watch {
    hwnd: HWND,
    hooks: Vec<HWINEVENTHOOK>,
    power: Vec<HPOWERNOTIFY>,
}
impl Watch {
    pub fn start(hwnd: HWND, coverage: bool, fixture_pid: Option<u32>) -> Result<(Self, Global)> {
        let mut watch = Self {
            hwnd,
            hooks: vec![],
            power: vec![],
        };
        // SAFETY: desktop owns hwnd until after Watch is dropped. Hooks are
        // out of context and unregistered on this same message-pumping thread.
        unsafe {
            WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION)?;
            for id in [GUID_CONSOLE_DISPLAY_STATE, GUID_POWER_SAVING_STATUS] {
                watch.power.push(RegisterPowerSettingNotification(
                    HANDLE(hwnd.0),
                    &id,
                    DEVICE_NOTIFY_WINDOW_HANDLE,
                )?);
            }
            let mut status = SYSTEM_POWER_STATUS::default();
            GetSystemPowerStatus(&mut status)?;
            let mut buffer = windows::core::PWSTR::null();
            let mut bytes = 0;
            WTSQuerySessionInformationW(
                None,
                WTS_CURRENT_SESSION,
                WTSSessionInfoEx,
                &mut buffer,
                &mut bytes,
            )?;
            // SAFETY: size and level are checked before accessing the level-1 union.
            let p = buffer.0.cast::<WTSINFOEXW>();
            let valid =
                !p.is_null() && bytes as usize >= size_of::<WTSINFOEXW>() && (*p).Level == 1;
            let locked =
                valid && (*p).Data.WTSInfoExLevel1.SessionFlags as u32 == WTS_SESSIONSTATE_LOCK;
            WTSFreeMemory(buffer.0.cast());
            if !valid {
                return Err("invalid session status".into());
            }
            if coverage {
                LISTENER.set(hwnd);
                for (lo, hi) in [
                    (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
                    (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
                    (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
                    (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
                    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
                ] {
                    let h = SetWinEventHook(
                        lo,
                        hi,
                        None,
                        Some(changed),
                        fixture_pid.unwrap_or(0),
                        0,
                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                    );
                    if h.is_invalid() {
                        return Err("WinEvent subscription failed".into());
                    }
                    watch.hooks.push(h);
                }
            }
            Ok((
                watch,
                Global {
                    locked,
                    saver: status.SystemStatusFlag != 0,
                    ..Default::default()
                },
            ))
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        LISTENER.set(HWND::default());
        PENDING.set(false);
        // SAFETY: every registration is owned here and the listener is still alive.
        unsafe {
            for h in self.hooks.drain(..) {
                let _ = UnhookWinEvent(h);
            }
            for h in self.power.drain(..) {
                let _ = UnregisterPowerSettingNotification(h);
            }
            let _ = WTSUnRegisterSessionNotification(self.hwnd);
        }
    }
}

fn rect(r: RECT) -> Rect {
    Rect {
        x: r.left,
        y: r.top,
        width: r.right.saturating_sub(r.left),
        height: r.bottom.saturating_sub(r.top),
    }
}
struct Snapshot {
    fixture_pid: Option<u32>,
    windows: Vec<pause::Window>,
}
unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
    // SAFETY: EnumWindows is synchronous. All Win32 output buffers are sized
    // locals and data is the caller's exclusively borrowed Snapshot.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || hwnd == GetShellWindow()
        {
            return true.into();
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let snapshot = &mut *(data.0 as *mut Snapshot);
        if pid == GetCurrentProcessId()
            || snapshot.fixture_pid.is_some_and(|expected| expected != pid)
        {
            return true.into();
        }
        let mut name = [0u16; 128];
        let n = GetClassNameW(hwnd, &mut name);
        if matches!(
            String::from_utf16_lossy(&name[..n as usize]).as_str(),
            "WorkerW" | "Progman" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return true.into();
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            std::ptr::from_mut(&mut cloaked).cast(),
            4,
        )
        .is_ok()
            && cloaked != 0
        {
            return true.into();
        }
        let mut r = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            std::ptr::from_mut(&mut r).cast(),
            size_of::<RECT>() as u32,
        )
        .is_err()
            && GetWindowRect(hwnd, &mut r).is_err()
        {
            return true.into();
        }
        snapshot.windows.push(pause::Window {
            bounds: rect(r),
            maximized: IsZoomed(hwnd).as_bool(),
        });
    }
    true.into()
}
pub(crate) fn snapshot(
    displays: &[Monitor],
    fixture_pid: Option<u32>,
) -> Result<Vec<Option<Cover>>> {
    let mut snapshot = Snapshot {
        fixture_pid,
        windows: vec![],
    };
    // SAFETY: the callback never retains the vector. The monitor structs have initialized sizes.
    unsafe {
        EnumWindows(
            Some(collect),
            LPARAM(std::ptr::from_mut(&mut snapshot) as isize),
        )?;
        displays
            .iter()
            .map(|m| {
                let h = MonitorFromPoint(
                    POINT {
                        x: m.bounds.x,
                        y: m.bounds.y,
                    },
                    MONITOR_DEFAULTTONULL,
                );
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                GetMonitorInfoW(h, &mut info).ok()?;
                Ok(pause::coverage(
                    m.bounds,
                    rect(info.rcWork),
                    &snapshot.windows,
                ))
            })
            .collect()
    }
}

pub fn eco(enabled: bool) -> Result<()> {
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: if enabled {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
        StateMask: if enabled {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
    };
    // SAFETY: process pseudo handle and fixed-size input live through the call.
    unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            std::ptr::from_ref(&state).cast(),
            size_of_val(&state) as u32,
        )?;
    }
    info!(enabled, "EcoQoS");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Exercise the actual listener subclass without locking or suspending Windows.
    #[test]
    fn listener_copies_power_payloads_and_preserves_overlap() -> Result<()> {
        #[repr(C)]
        struct Setting {
            guid: windows::core::GUID,
            len: u32,
            value: u32,
        }
        let listener = hidden(0, 0)?;
        let mut g = Global::default();
        // SAFETY: the hidden window and all simulated notification payloads are
        // owned by this thread. SendMessage completes before any payload expires.
        unsafe {
            SetWindowSubclass(listener.0, Some(events), 1, 0xffff).ok()?;
            let send = |msg, code, ptr| {
                SendMessageW(
                    listener.0,
                    msg,
                    Some(WPARAM(code as usize)),
                    Some(LPARAM(ptr)),
                );
                let mut m = MSG::default();
                assert!(
                    PeekMessageW(&mut m, Some(listener.0), POLICY, POLICY, PM_REMOVE).as_bool()
                );
                (m.wParam, m.lParam)
            };
            let apply = |state: &mut Global, (wp, lp)| signal(state, wp, lp);
            let power = |guid, value| {
                let s = Setting {
                    guid,
                    len: 4,
                    value,
                };
                send(
                    WM_POWERBROADCAST,
                    PBT_POWERSETTINGCHANGE,
                    std::ptr::from_ref(&s) as isize,
                )
            };
            apply(&mut g, send(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK, 0));
            apply(&mut g, send(WM_POWERBROADCAST, PBT_APMSUSPEND, 0));
            apply(&mut g, power(GUID_CONSOLE_DISPLAY_STATE, 0));
            apply(&mut g, power(GUID_POWER_SAVING_STATUS, 1));
            assert!(g.locked && g.sleeping && g.display_off && g.saver);
            apply(&mut g, send(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC, 0));
            apply(&mut g, send(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK, 0));
            assert!(!g.locked && !g.sleeping && g.display_off && g.saver);
            apply(&mut g, power(GUID_POWER_SAVING_STATUS, 0));
            apply(&mut g, power(GUID_CONSOLE_DISPLAY_STATE, 1));
            assert_eq!(g, Global::default());
        }
        Ok(())
    }
}
