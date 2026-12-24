//! Manager-only state. This never travels over host IPC.
use crate::config::{Config, local};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wallpaper {
    Aurora,
    Video(PathBuf),
    Project(String),
}
impl Wallpaper {
    pub fn global(cfg: &Config) -> Self {
        if let Some(key) = &cfg.project {
            Self::Project(key.clone())
        } else if let Some(path) = &cfg.video {
            Self::Video(path.clone())
        } else {
            Self::Aurora
        }
    }
}

#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub light: bool,
    pub folder: Option<PathBuf>,
    pub recent: Vec<Wallpaper>,
}
impl Preferences {
    fn remember(&mut self, item: Wallpaper) {
        self.recent.retain(|old| old != &item);
        self.recent.insert(0, item);
        self.recent.truncate(10);
    }
    pub fn applied(&mut self, before: &Config, after: &Config) {
        if Wallpaper::global(before) != Wallpaper::global(after) {
            self.remember(Wallpaper::global(before));
            self.remember(Wallpaper::global(after));
        }
        for (id, key) in &before.projects {
            if after.projects.get(id) != Some(key) {
                self.remember(Wallpaper::Project(key.clone()));
            }
        }
        for (id, key) in &after.projects {
            if before.projects.get(id) != Some(key) {
                self.remember(Wallpaper::Project(key.clone()));
            }
        }
    }
}
pub fn video_path(p: &Path) -> bool {
    local(p, &["mp4", "mkv", "webm"])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_only_records_changed_assignments() {
        let mut cfg = Config::default();
        let mut prefs = Preferences::default();
        let old = cfg.clone();
        cfg.autostart = false;
        prefs.applied(&old, &cfg);
        assert!(prefs.recent.is_empty());
        for i in 0..12 {
            let old = cfg.clone();
            cfg.video = Some(format!("{i}.mp4").into());
            prefs.applied(&old, &cfg);
        }
        assert_eq!(prefs.recent.len(), 10);
        let old = cfg.clone();
        cfg.video = Some("10.mp4".into());
        prefs.applied(&old, &cfg);
        assert_eq!(prefs.recent[0], Wallpaper::global(&cfg));
        assert_eq!(prefs.recent[1], Wallpaper::global(&old));
        let old = cfg.clone();
        cfg.projects.insert("second".into(), "test".into());
        prefs.applied(&old, &cfg);
        assert_eq!(prefs.recent[0], Wallpaper::Project("test".into()));
    }
    #[test]
    fn preferences_round_trip() {
        use crate::config::{decode, encode};
        let mut prefs: Preferences = decode(b"{}").unwrap();
        assert!(!prefs.light);
        prefs.light = true;
        prefs.folder = Some("Wallpapers".into());
        prefs.remember(Wallpaper::Aurora);
        let read: Preferences = decode(&encode(&prefs).unwrap()).unwrap();
        assert!(read.light);
        assert_eq!(read.folder, prefs.folder);
        assert_eq!(read.recent, prefs.recent);
    }
}
