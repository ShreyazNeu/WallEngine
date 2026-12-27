//! Shared settings and wire protocol. Only the host persists revisions.
use crate::layout::{Fit, Monitor};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub const VERSION: u32 = 1;
pub const LIMIT: usize = 65536;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Display {
    pub enabled: bool,
    pub fit: Fit,
    pub fps: u32,
    pub scale: f32,
}
impl Display {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=240).contains(&self.fps) || !(self.scale > 0. && self.scale <= 1.) {
            return Err("Invalid frame limit or scale".into());
        }
        Ok(())
    }
}
impl Default for Display {
    fn default() -> Self {
        Self {
            enabled: true,
            fit: Fit::Fill,
            fps: 30,
            scale: 1.,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    pub autostart: bool,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub projects: BTreeMap<String, String>,
    pub video: Option<PathBuf>,
    pub preview: Option<PathBuf>,
    pub adapter: Option<String>,
    pub software: bool,
    pub defaults: Display,
    pub displays: BTreeMap<String, Display>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            version: VERSION,
            autostart: true,
            project: None,
            projects: BTreeMap::new(),
            video: None,
            preview: None,
            adapter: None,
            software: false,
            defaults: Display::default(),
            displays: BTreeMap::new(),
        }
    }
}

pub(crate) fn local(path: &Path, types: &[&str]) -> bool {
    let Some(s) = path.to_str() else { return false };
    let bytes = s.as_bytes();
    path.is_absolute()
        && bytes.len() > 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && !s[2..].contains([':', '\0'])
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| types.iter().any(|t| e.eq_ignore_ascii_case(t)))
}
impl Config {
    pub fn selection(&self, id: &str) -> Option<&str> {
        self.projects
            .get(id)
            .or(self.project.as_ref())
            .map(String::as_str)
    }
    pub fn display(&self, id: &str) -> &Display {
        self.displays.get(id).unwrap_or(&self.defaults)
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.projects.len() > 64
            || self
                .projects
                .keys()
                .any(|id| id.is_empty() || id.len() > 1024)
            || self
                .project
                .iter()
                .chain(self.projects.values())
                .any(|key| !crate::project::valid_key(key))
            || (self.project.is_some() && (self.video.is_some() || self.preview.is_some()))
        {
            return Err("Invalid project assignment".into());
        }
        if self.version != VERSION {
            return Err("Unsupported settings version".into());
        }
        if self
            .video
            .as_deref()
            .is_some_and(|p| !local(p, &["mp4", "mkv", "webm"]))
            || self
                .preview
                .as_deref()
                .is_some_and(|p| !local(p, &["png", "jpg", "jpeg"]))
        {
            return Err("Expected a local video or preview file".into());
        }
        if self.displays.len() > 64 || self.displays.keys().any(|k| k.is_empty() || k.len() > 1024)
        {
            return Err("Invalid display identifiers".into());
        }
        for d in self.displays.values().chain([&self.defaults]) {
            d.validate()?
        }
        if self
            .adapter
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.contains('\0') || s.len() > 256)
        {
            return Err("Invalid adapter".into());
        }
        if encode(self)?.len() > LIMIT / 2 {
            return Err("Settings too large".into());
        }
        Ok(())
    }
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        let cfg: Self = decode(data)?;
        cfg.validate()?;
        Ok(cfg)
    }
}
/// Highest priority transient state across all displays.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Activity {
    #[default]
    Idle,
    Held,
    Starting,
    Releasing,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Snapshot {
    pub config: Config,
    pub monitors: Vec<Monitor>,
    pub manual: bool,
    pub running: Vec<String>,
    #[serde(default)]
    pub activity: Activity,
    pub preview: Option<PathBuf>,
    pub private_bytes: usize,
    pub revision: u64,
}
#[derive(Serialize, Deserialize, Debug)]
pub enum Action {
    Read,
    Open,
    Toggle,
    Apply { revision: u64, config: Config },
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub action: Action,
}
pub type Reply = Result<Snapshot, String>;
pub fn encode<T: Serialize>(data: &T) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec(data).map_err(|e| e.to_string())?;
    if bytes.len() > LIMIT {
        return Err("Message too large".into());
    }
    Ok(bytes)
}
pub fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    if bytes.len() > LIMIT {
        return Err("Message too large".into());
    }
    serde_json::from_slice(bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_and_override() {
        let mut c = Config {
            autostart: false,
            ..Default::default()
        };
        c.displays.insert(
            "left".into(),
            Display {
                fps: 24,
                ..Default::default()
            },
        );
        let saved = Config::parse(&encode(&c).unwrap()).unwrap();
        assert_eq!(saved, c);
        assert_eq!(saved.display("left").fps, 24);
        assert_eq!(saved.display("right").fps, 30);
    }
    #[test]
    fn rejects_bad_settings() {
        let c = Config::default();
        for (key, val) in [("version", 3), ("unexpected", 0)] {
            let mut v = serde_json::to_value(&c).unwrap();
            v[key] = val.into();
            assert!(Config::parse(&encode(&v).unwrap()).is_err());
        }
        for bad in [
            "https://host/movie.mp4",
            r"\\host\share\movie.mp4",
            "relative.mp4",
            r"C:\data\file.exe",
        ] {
            assert!(
                Config {
                    video: Some(bad.into()),
                    ..Default::default()
                }
                .validate()
                .is_err()
            );
        }
        assert!(Config::parse(&vec![0; LIMIT + 1]).is_err());
        let mut invalid = c;
        invalid.defaults.fps = 0;
        assert!(invalid.validate().is_err());
        invalid.defaults.fps = 30;
        invalid.defaults.scale = 1.1;
        assert!(invalid.validate().is_err());
    }
}
