//! Durable ownership record for static Windows pictures.
use super::Result;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use tracing::{info, warn};
use windows::{
    Win32::{
        Foundation::GENERIC_READ, Graphics::Imaging::*, Storage::FileSystem::*, System::Com::*,
        UI::Shell::*,
    },
    core::{HSTRING, PWSTR},
};

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Picture {
    id: String,
    original: String,
    applied: String,
    pending: Option<String>,
}
impl Picture {
    fn owns(&self, path: &str) -> bool {
        path == self.applied || self.pending.as_deref() == Some(path)
    }
}
#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Journal {
    position: i32,
    pictures: Vec<Picture>,
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balances the successful STA initialization on this thread.
        unsafe { CoUninitialize() }
    }
}
pub struct Wallpaper {
    api: IDesktopWallpaper,
    _apartment: Apartment,
    _lock: fs::File,
    journal: PathBuf,
}

fn take_string(value: PWSTR) -> Result<String> {
    // SAFETY: IDesktopWallpaper returns a task-allocated, terminated string.
    unsafe {
        if value.is_null() {
            return Err("empty COM result".into());
        }
        let text = value.to_string();
        CoTaskMemFree(Some(value.0.cast()));
        Ok(text?)
    }
}

impl Wallpaper {
    pub fn open(root: &Path) -> Result<Self> {
        fs::create_dir_all(root)?;
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(root.join("host.lock"))?;
        // SAFETY: the UI thread owns this apartment and drops the API before uninitializing.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let apartment = Apartment;
            let api = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
            Ok(Self {
                api,
                _apartment: apartment,
                _lock: lock,
                journal: root.join("recovery.json"),
            })
        }
    }
    fn read(&self) -> Result<Option<Journal>> {
        match fs::read(&self.journal) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn save(&self, state: &Journal) -> Result<()> {
        let temp = self.journal.with_extension("tmp");
        let file = fs::File::create(&temp)?;
        serde_json::to_writer(&file, state)?;
        file.sync_all()?;
        drop(file);
        // SAFETY: both local paths belong to this instance under its exclusive lock.
        unsafe {
            MoveFileExW(
                &HSTRING::from(temp.as_os_str()),
                &HSTRING::from(self.journal.as_os_str()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )?;
        }
        Ok(())
    }
    fn current(&self, id: &str) -> Result<String> {
        // SAFETY: the monitor identifier and COM apartment live through this query.
        take_string(unsafe { self.api.GetWallpaper(&HSTRING::from(id))? })
    }
    fn set(&self, id: &str, path: &str) -> Result<()> {
        // SAFETY: validated local file and monitor strings live through the call.
        unsafe {
            self.api
                .SetWallpaper(&HSTRING::from(id), &HSTRING::from(path))?;
        }
        if self.current(id)? != path {
            return Err("Windows did not confirm the selected picture".into());
        }
        Ok(())
    }
    pub fn validate(&self, path: &Path) -> Result<()> {
        // SAFETY: WIC runs on the initialized STA. A single pixel fits in this
        // buffer for the supported PNG/JPEG formats. No WIC pointer escapes.
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let decoder = factory.CreateDecoderFromFilename(
                &HSTRING::from(path.as_os_str()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )?;
            let frame = decoder.GetFrame(0)?;
            let (mut w, mut h) = (0, 0);
            frame.GetSize(&mut w, &mut h)?;
            if w == 0 || h == 0 {
                return Err("empty preview".into());
            }
            frame.CopyPixels(
                &WICRect {
                    X: (w - 1) as i32,
                    Y: (h - 1) as i32,
                    Width: 1,
                    Height: 1,
                },
                32,
                &mut [0u8; 32],
            )?;
            info!(w, h, "validated static picture");
        }
        Ok(())
    }
    pub fn apply(&self, preview: &Path) -> Result<()> {
        self.apply_to(preview, None)
    }
    pub fn apply_to(&self, preview: &Path, only: Option<&str>) -> Result<()> {
        self.apply_picture(preview, only, false)
    }
    pub fn refresh_owned(&self, preview: &Path, id: &str) -> Result<()> {
        self.apply_picture(preview, Some(id), true)
    }
    fn apply_picture(&self, preview: &Path, only: Option<&str>, refresh: bool) -> Result<()> {
        self.validate(preview)?;
        let path = preview.to_str().ok_or("invalid preview path")?;
        // SAFETY: query only connected monitors on the owning COM thread.
        let mut state = unsafe {
            if self.api.GetStatus()?.contains(DSS_SLIDESHOW) {
                return Err("only static pictures are supported".into());
            }
            let mut state = self.read()?.unwrap_or(Journal {
                position: self.api.GetPosition()?.0,
                pictures: vec![],
            });
            for i in 0..self.api.GetMonitorDevicePathCount()? {
                let id = take_string(self.api.GetMonitorDevicePathAt(i)?)?;
                if only.is_some_and(|target| !target.eq_ignore_ascii_case(&id)) {
                    continue;
                }
                if self.api.GetMonitorRECT(&HSTRING::from(&id)).is_err() {
                    continue;
                }
                let current = self.current(&id)?;
                if current.is_empty() || !Path::new(&current).is_file() {
                    return Err("original picture is not restorable".into());
                }
                let prior = state.pictures.iter().position(|p| p.id == id);
                let original = match prior {
                    Some(n) if state.pictures[n].owns(&current) => {
                        state.pictures[n].original.clone()
                    }
                    _ if refresh => {
                        info!("leaving changed Windows picture untouched during deep pause");
                        return Ok(());
                    }
                    _ => current.clone(),
                };
                self.validate(Path::new(&original))?;
                let picture = Picture {
                    id,
                    original,
                    applied: current,
                    pending: Some(path.to_string()),
                };
                if let Some(n) = prior {
                    state.pictures[n] = picture
                } else {
                    state.pictures.push(picture)
                }
            }
            state
        };
        self.save(&state)?;
        let mut count = 0;
        for i in 0..state.pictures.len() {
            let p = &mut state.pictures[i];
            if only.is_some_and(|target| !target.eq_ignore_ascii_case(&p.id))
                || p.pending.as_deref() != Some(path)
            {
                continue;
            }
            if self.current(&p.id)? != p.applied {
                return Err("picture changed before preview application".into());
            }
            self.set(&p.id, path)?;
            p.applied = path.to_string();
            p.pending = None;
            self.save(&state)?;
            count += 1;
        }
        if count == 0 {
            return Err("no connected wallpaper targets".into());
        }
        info!(count, "preview applied and verified");
        Ok(())
    }
    /// Leave a stale journal intact until explicit launch or restore. Repeated
    /// sign-ins must also leave a newer Windows picture alone.
    pub fn can_resume(&self) -> Result<bool> {
        let Some(state) = self.read()? else {
            return Ok(true);
        };
        for p in state.pictures {
            let current = self.current(&p.id).ok();
            if !wallengine_core::video::can_resume(
                current.as_deref(),
                &p.applied,
                p.pending.as_deref(),
                Path::new(&p.original).is_file(),
            ) {
                warn!(
                    "automatic recovery skipped: changed picture, missing original or unavailable display"
                );
                return Ok(false);
            }
        }
        Ok(true)
    }
    /// Only paths generated in this process are candidates. Disconnected
    /// monitors and interrupted transactions can still reference an older file.
    pub fn prune_previews(&self, retired: &mut Vec<PathBuf>) -> Result<()> {
        let journal = self.read()?;
        retired.retain(|file| {
            let Some(path) = file.to_str() else {
                return true;
            };
            if journal.as_ref().is_some_and(|j| {
                j.pictures
                    .iter()
                    .any(|p| p.owns(path) || p.original == path)
            }) {
                return true;
            }
            fs::remove_file(file).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound)
        });
        Ok(())
    }
    pub fn restore(&self) -> Result<()> {
        let Some(mut state) = self.read()? else {
            return Ok(());
        };
        let mut unresolved = vec![];
        for p in state.pictures {
            let Ok(current) = self.current(&p.id) else {
                unresolved.push(p);
                continue;
            };
            if !p.owns(&current) || current == p.original {
                info!("leaving current Windows picture unchanged");
                continue;
            }
            let owned = p
                .pending
                .as_deref()
                .filter(|v| *v == current)
                .unwrap_or(&p.applied);
            if !wallengine_core::video::restore(
                Some(&current),
                owned,
                Path::new(&p.original).is_file(),
            ) || self.validate(Path::new(&p.original)).is_err()
                || self.set(&p.id, &p.original).is_err()
            {
                warn!("unable to restore original, keeping recovery record");
                unresolved.push(p);
            } else {
                info!("original wallpaper restored and verified")
            }
        }
        // Applying an image never changes global position. Preserve any user edit to it.
        if unresolved.is_empty() {
            fs::remove_file(&self.journal)?;
            Ok(())
        } else {
            state.pictures = unresolved;
            self.save(&state)?;
            Err("wallpaper recovery incomplete".into())
        }
    }
}

#[test]
fn journal_handles_interrupted_switch_and_newer_user_picture() {
    let data=br#"{"position":4,"pictures":[{"id":"panel","original":"first","applied":"old","pending":"next"}]}"#;
    let state: Journal = serde_json::from_slice(data).unwrap();
    let p = &state.pictures[0];
    assert!(p.owns("old") && p.owns("next"));
    assert!(!p.owns("manual"));
    assert_eq!(
        serde_json::from_slice::<Journal>(&serde_json::to_vec(&state).unwrap()).unwrap(),
        state
    );
    assert!(serde_json::from_slice::<Journal>(b"{}").is_err());
}
