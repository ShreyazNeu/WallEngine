use super::*;
use desktop::Event;
use windows::Win32::UI::Shell::*;

pub const INPUT: u32 = WM_APP + 6;
pub const CALLBACK: u32 = WM_APP + 5;
pub struct Tray(NOTIFYICONDATAW);
impl Tray {
    pub fn new(hwnd: HWND) -> Result<Self> {
        let pixels: &[u8; 4096] = include_bytes!(concat!(env!("OUT_DIR"), "/tray.bgra"));
        // SAFETY: CreateIcon copies both the 32x32 AND mask and bottom-up BGRA bitmap.
        let icon =
            unsafe { CreateIcon(None, 32, 32, 1, 32, [0u8; 128].as_ptr(), pixels.as_ptr())? };
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            hIcon: icon,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: CALLBACK,
            ..Default::default()
        };
        for (slot, c) in data
            .szTip
            .iter_mut()
            .zip("WallEngine · Open settings".encode_utf16())
        {
            *slot = c;
        }
        let tray = Self(data);
        tray.install()?;
        Ok(tray)
    }
    pub fn install(&self) -> Result<()> {
        // SAFETY: the notification record owns the icon and references the live listener.
        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &self.0).as_bool()
                && !Shell_NotifyIconW(NIM_MODIFY, &self.0).as_bool()
            {
                return Err("Unable to register the tray icon".into());
            }
        }
        info!("tray registered");
        Ok(())
    }
    pub fn click(&self, msg: u32, paused: bool) -> Result<Option<Event>> {
        if msg == WM_LBUTTONUP {
            return Ok(Some(Event::Settings));
        }
        if msg != WM_RBUTTONUP && msg != WM_CONTEXTMENU {
            return Ok(None);
        }
        // SAFETY: this UI thread owns the menu and listener during the modal call.
        unsafe {
            let mut p = POINT::default();
            GetCursorPos(&mut p)?;
            let menu = CreatePopupMenu()?;
            let result = (|| -> Result<_> {
                AppendMenuW(menu, MF_STRING, 1, w!("Open WallEngine"))?;
                AppendMenuW(
                    menu,
                    MF_STRING,
                    2,
                    if paused {
                        w!("Resume wallpaper")
                    } else {
                        w!("Pause wallpaper")
                    },
                )?;
                AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?;
                AppendMenuW(menu, MF_STRING, 3, w!("Exit and restore wallpaper"))?;
                let _ = SetForegroundWindow(self.0.hWnd);
                let id = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_RIGHTBUTTON,
                    p.x,
                    p.y,
                    None,
                    self.0.hWnd,
                    None,
                )
                .0;
                let _ = PostMessageW(Some(self.0.hWnd), WM_NULL, WPARAM(0), LPARAM(0));
                Ok(match id {
                    1 => Some(Event::Settings),
                    2 => Some(Event::Toggle),
                    3 => Some(Event::Exit),
                    _ => None,
                })
            })();
            let _ = DestroyMenu(menu);
            result
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: unregister before destroying our private icon and the listener.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.0);
            let _ = DestroyIcon(self.0.hIcon);
        }
    }
}

#[test]
#[ignore = "requires an interactive Explorer notification area"]
fn recover_tray() -> Result<()> {
    let listener = hidden(0, 0)?;
    let tray = Tray::new(listener.0)?;
    // SAFETY: simulate loss of only our test icon, then check registration.
    unsafe {
        assert!(Shell_NotifyIconW(NIM_DELETE, &tray.0).as_bool());
        tray.install()?;
        assert!(Shell_NotifyIconW(NIM_MODIFY, &tray.0).as_bool());
    }
    assert!(matches!(
        tray.click(WM_LBUTTONUP, false)?,
        Some(Event::Settings)
    ));
    Ok(())
}
