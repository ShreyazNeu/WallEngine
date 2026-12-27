//! Host owns the user-scoped endpoint for the lifetime of this process.
use super::*;
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::Path,
    sync::mpsc,
    thread,
    time::Duration,
};
use wallengine_core::config::*;
use windows::{
    Win32::{
        Security::{Authorization::*, *},
        Storage::FileSystem::*,
        System::{Pipes::*, ProcessStatus::*, Registry::*, Threading::*},
    },
    core::{HSTRING, PWSTR},
};

// Keep the launcher handshake independent of the saved configuration schema.
// Older hosts must reject Open before they can start the legacy manager.
const IPC_VERSION: u32 = 2;

fn status_name(pid: u32) -> HSTRING {
    HSTRING::from(format!(r"Local\WallEngine.Status.{pid}"))
}

/// A wakeup only. The manager reads the actual state over its existing pipe.
pub fn signal_status(pid: u32) {
    // SAFETY: the name lives through OpenEventW and we own the returned handle.
    unsafe {
        if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, &status_name(pid)) {
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
        }
    }
}

/// Wait only in the on-demand manager. Coalesce transitions and resample once
/// after deferred graphics allocations have had time to settle.
pub fn watch_status(notify: impl Fn() + Send + 'static) -> Result<()> {
    // SAFETY: default security, auto-reset, and a valid name for this call.
    let event = unsafe { CreateEventW(None, false, false, &status_name(std::process::id()))? };
    // SAFETY: transfer the newly created handle exactly once to the waiting thread.
    let owned = unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(event.0) };
    thread::Builder::new()
        .name("status".into())
        .spawn(move || {
            let mut timeout = 12_000;
            loop {
                // SAFETY: owned keeps the event alive for the entire wait.
                let result = unsafe { WaitForSingleObject(HANDLE(owned.as_raw_handle()), timeout) };
                timeout = match result {
                    WAIT_OBJECT_0 => 12_000,
                    WAIT_TIMEOUT => INFINITE,
                    _ => break,
                };
                notify();
            }
        })?;
    Ok(())
}

fn sid() -> Result<String> {
    // SAFETY: token, aligned buffer and SID stay live until conversion. LocalFree
    // matches the string allocated by ConvertSidToStringSidW.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = std::os::windows::io::OwnedHandle::from_raw_handle(token.0);
        let mut data = [0usize; 128];
        let mut size = 0;
        GetTokenInformation(
            HANDLE(token.as_raw_handle()),
            TokenUser,
            Some(data.as_mut_ptr().cast()),
            size_of_val(&data) as u32,
            &mut size,
        )?;
        let mut p = PWSTR::null();
        ConvertSidToStringSidW((*data.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut p)?;
        let s = p.to_string();
        let _ = LocalFree(Some(HLOCAL(p.0.cast())));
        Ok(s?)
    }
}
fn name(sid: &str, check: bool) -> String {
    format!(
        r"\\.\pipe\WallEngine.{}.{}",
        if check { "test" } else { "user" },
        sid
    )
}
fn pipe(check: bool) -> Result<File> {
    let user = sid()?;
    let acl = HSTRING::from(format!("D:P(A;;GA;;;{user})"));
    // SAFETY: the descriptor lives through CreateNamedPipe and the returned
    // synchronous duplex handle transfers ownership to File exactly once.
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&acl, SDDL_REVISION_1, &mut sd, None)?;
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        let handle = CreateNamedPipeW(
            &HSTRING::from(name(&user, check)),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_REJECT_REMOTE_CLIENTS,
            1,
            LIMIT as u32 + 4,
            LIMIT as u32 + 4,
            2000,
            Some(&security),
        );
        let err = windows::core::Error::from_thread();
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        if handle.is_invalid() {
            return Err(err.into());
        }
        Ok(File::from_raw_handle(handle.0))
    }
}
fn read(r: &mut impl Read) -> Result<Vec<u8>> {
    let mut size = [0; 4];
    r.read_exact(&mut size)?;
    let len = u32::from_le_bytes(size) as usize;
    if len > LIMIT {
        return Err("Oversized message".into());
    }
    let mut bytes = vec![0; len];
    r.read_exact(&mut bytes)?;
    Ok(bytes)
}
fn write(w: &mut impl Write, bytes: &[u8]) -> Result<()> {
    w.write_all(&(bytes.len() as u32).to_le_bytes())?;
    w.write_all(bytes)?;
    Ok(())
}
pub fn call(action: Action, check: bool) -> Reply {
    let send = || -> Result<Reply> {
        let path = name(&sid()?, check);
        // SAFETY: path storage remains valid during the bounded availability wait.
        unsafe {
            WaitNamedPipeW(&HSTRING::from(&path), 2000).ok()?;
        }
        let mut stream = OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(path)?;
        write(
            &mut stream,
            &encode(&Request {
                version: IPC_VERSION,
                action,
            })?,
        )?;
        Ok(decode(&read(&mut stream)?)?)
    };
    send().unwrap_or_else(|e| Err(e.to_string()))
}

pub type Mail = (Action, mpsc::Sender<Reply>);
pub fn listen(wake: desktop::Wake, check: bool) -> Result<mpsc::Receiver<Mail>> {
    let mut stream = pipe(check)?;
    let (tx, rx) = mpsc::channel();
    // One blocking accept thread. The host creates this once and exits with the
    // session. No interval timer or GUI dependency is needed for an idle pipe.
    thread::Builder::new()
        .name("settings IPC".into())
        .spawn(move || {
            let h = HANDLE(stream.as_raw_handle());
            loop {
                // SAFETY: the worker owns this synchronous handle throughout.
                if let Err(e) = unsafe { ConnectNamedPipe(h, None) }
                    && e.code() != ERROR_PIPE_CONNECTED.to_hresult()
                {
                    break;
                }
                let reply = (|| -> Result<Reply> {
                    let request: Request = decode(&read(&mut stream)?)?;
                    if request.version != IPC_VERSION {
                        return Err("Incompatible settings client".into());
                    }
                    let (respond, wait) = mpsc::channel();
                    tx.send((request.action, respond))
                        .map_err(|_| "host stopped")?;
                    wake.signal();
                    Ok(wait.recv_timeout(Duration::from_secs(6))?)
                })()
                .unwrap_or_else(|e| Err(e.to_string()));
                let bytes =
                    encode(&reply).unwrap_or_else(|_| br#"{"Err":"Response too large"}"#.to_vec());
                let _ = write(&mut stream, &bytes);
                // SAFETY: borrowed handle stays open. Finish delivering a reply before disconnect.
                unsafe {
                    let _ = FlushFileBuffers(h);
                    let _ = DisconnectNamedPipe(h);
                }
            }
        })?;
    Ok(rx)
}

pub fn private_bytes() -> usize {
    let mut mem = PROCESS_MEMORY_COUNTERS_EX2::default();
    // SAFETY: process pseudo handle and full-sized writable PSAPI buffer.
    unsafe {
        let _ = GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::from_mut(&mut mem).cast(),
            size_of_val(&mem) as u32,
        );
    }
    mem.PrivateWorkingSetSize
}

pub fn save(root: &Path, cfg: &Config) -> Result<()> {
    cfg.validate()?;
    let temp = root.join("settings.tmp");
    let path = root.join("settings.json");
    let mut file = File::create(&temp)?;
    file.write_all(&encode(cfg)?)?;
    file.sync_all()?;
    drop(file);
    // SAFETY: both paths use the same per-user directory under the host lock.
    unsafe {
        MoveFileExW(
            &HSTRING::from(temp.as_os_str()),
            &HSTRING::from(path.as_os_str()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )?;
    }
    Ok(())
}
pub fn load(root: &Path) -> Result<Config> {
    let file = match File::open(root.join("settings.json")) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = vec![];
    file.take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
    Ok(Config::parse(&bytes)?)
}
pub fn startup(enabled: bool) -> Result<()> {
    registration(enabled, false)
}
pub fn registration(enabled: bool, test: bool) -> Result<()> {
    let key = if test {
        w!(r"Software\WallEngine\InstallerCheck")
    } else {
        w!(r"Software\Microsoft\Windows\CurrentVersion\Run")
    };
    startup_value(key, enabled)
}
fn startup_value(key: PCWSTR, enabled: bool) -> Result<()> {
    let command = HSTRING::from(format!(
        "\"{}\" --startup",
        std::env::current_exe()?.display()
    ));
    // SAFETY: predefined current-user key, terminated strings and REG_SZ byte count includes NUL.
    unsafe {
        if enabled {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                w!("WallEngine"),
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                ((command.len() + 1) * 2) as u32,
            )
            .ok()?;
        } else {
            // Do not remove a registration replaced by another installation.
            let mut data = [0u16; 32768];
            let mut len = size_of_val(&data) as u32;
            let status = RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                w!("WallEngine"),
                RRF_RT_REG_SZ,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut len),
            );
            if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
                return Ok(());
            }
            status.ok()?;
            if data[..(len as usize / 2).saturating_sub(1)] != command[..] {
                return Ok(());
            }
            let result = RegDeleteKeyValueW(HKEY_CURRENT_USER, key, w!("WallEngine"));
            if result != ERROR_FILE_NOT_FOUND && result != ERROR_PATH_NOT_FOUND {
                result.ok()?;
            }
        }
    }
    Ok(())
}

pub fn manager_window(pid: u32, close: bool) {
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: EnumWindows lends handles and the caller retains the PID and flag.
        unsafe {
            let mut owner = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            let (pid, close) = *(data.0 as *const (u32, bool));
            if owner == pid && IsWindowVisible(hwnd).as_bool() {
                if close {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    return true.into();
                }
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
                return false.into();
            }
        }
        true.into()
    }
    let target = (pid, close);
    // SAFETY: target lives until synchronous enumeration returns.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&target as *const _ as isize));
    }
}

pub fn choose_video() -> Option<std::path::PathBuf> {
    choose(false)
}
pub fn choose_project() -> Option<std::path::PathBuf> {
    choose(true)
}
fn choose(project: bool) -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Controls::Dialogs::*;
    let mut path = vec![0u16; 32768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        lpstrFilter: if project {
            w!("WallEngine project\0project.json\0\0")
        } else {
            w!("Video files\0*.mp4;*.mkv;*.webm\0\0")
        },
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    // SAFETY: writable buffer and double-terminated filter live through the modal dialog.
    unsafe {
        if !GetOpenFileNameW(&mut dialog).as_bool() {
            return None;
        }
    }
    let end = path.iter().position(|&v| v == 0)?;
    String::from_utf16(&path[..end]).ok().map(Into::into)
}
pub fn choose_folder() -> Result<Option<std::path::PathBuf>> {
    use windows::Win32::{System::Com::*, UI::Shell::*};
    // SAFETY: initialize this UI thread for the modal dialog, release all COM
    // references before balancing initialization, and free the shell-owned string once.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = (|| -> windows::core::Result<_> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(
                dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT,
            )?;
            if let Err(e) = dialog.Show(Some(
                windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow(),
            )) {
                if e.code() == ERROR_CANCELLED.to_hresult() {
                    return Ok(None);
                }
                return Err(e);
            }
            let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let selected = path.to_string();
            CoTaskMemFree(Some(path.0.cast()));
            Ok(Some(std::path::PathBuf::from(selected?)))
        })();
        CoUninitialize();
        Ok(result?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    #[ignore = "exercises a temporary non-startup registry key"]
    fn registry_roundtrip() -> Result<()> {
        let key = HSTRING::from(format!(r"Software\WallEngineTest-{}", std::process::id()));
        let key = PCWSTR(key.as_ptr());
        startup_value(key, true)?;
        let mut data = [0u16; 1024];
        let mut len = size_of_val(&data) as u32;
        // SAFETY: the private test key uses our process ID and the output buffer size is in bytes.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                w!("WallEngine"),
                RRF_RT_REG_SZ,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut len),
            )
            .ok()?;
            let command = String::from_utf16(&data[..len as usize / 2 - 1])?;
            startup_value(key, false)?;
            let absent = RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                w!("WallEngine"),
                RRF_RT_REG_SZ,
                None,
                None,
                None,
            );
            RegDeleteKeyW(HKEY_CURRENT_USER, key).ok()?;
            assert_eq!(absent, ERROR_FILE_NOT_FOUND);
            assert_eq!(
                command,
                format!("\"{}\" --startup", std::env::current_exe()?.display())
            );
        }
        Ok(())
    }

    #[test]
    fn manager_receives_status_wakeup() -> Result<()> {
        let (tx, rx) = mpsc::channel();
        watch_status(move || {
            let _ = tx.send(());
        })?;
        signal_status(std::process::id());
        rx.recv_timeout(Duration::from_secs(2))?;
        Ok(())
    }

    #[test]
    fn bounded_messages() {
        assert!(read(&mut &u32::MAX.to_le_bytes()[..]).is_err());
        let mut buf = vec![];
        write(&mut buf, b"OK").unwrap();
        assert_eq!(read(&mut &buf[..]).unwrap(), b"OK");
    }
    #[test]
    fn persisted_opt_out() -> Result<()> {
        let root = std::env::temp_dir().join(format!("wallengine-config-{}", std::process::id()));
        fs::create_dir(&root)?;
        let mut cfg = load(&root)?;
        assert!(cfg.autostart);
        cfg.autostart = false;
        save(&root, &cfg)?;
        assert_eq!(load(&root)?, cfg);
        fs::remove_file(root.join("settings.json"))?;
        fs::remove_dir(root)?;
        Ok(())
    }
}
