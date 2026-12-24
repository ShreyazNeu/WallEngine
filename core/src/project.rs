//! Project boundary shared by the importer and the host.
use crate::{
    config::{Display, LIMIT, decode},
    layout::Fit,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};
type Result<T> = std::result::Result<T, String>;

pub fn bounded(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() > limit {
        return Err("Asset exceeds size limit".into());
    }
    Ok(bytes)
}
pub fn asset(root: &Path, name: &str) -> Result<PathBuf> {
    let path = Path::new(name);
    if name.contains([':', '\0'])
        || path
            .components()
            .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
    {
        return Err(format!("Invalid relative asset: {name}"));
    }
    let file = root.join(path);
    if !file.is_file()
        || !file
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(root.canonicalize().map_err(|e| e.to_string())?)
    {
        return Err(format!("Missing or external asset: {name}"));
    }
    Ok(file)
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    version: u32,
    title: String,
    #[serde(rename = "type")]
    kind: String,
    source: String,
    preview: Option<String>,
    #[serde(default)]
    textures: Vec<String>,
    fps_cap: Option<u32>,
    render_scale: Option<f32>,
    fit: Option<String>,
}
pub struct Project {
    pub title: String,
    pub source: PathBuf,
    pub preview: Option<PathBuf>,
    pub textures: Vec<PathBuf>,
    pub display: Display,
    pub video: bool,
}
impl Project {
    pub fn open(path: &Path) -> Result<Self> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        let root = path.parent().ok_or("Missing folder")?;
        if path.file_name().is_none_or(|s| s != "project.json")
            || path.to_string_lossy().starts_with(r"\\")
        {
            return Err("Select a local project.json".into());
        }
        let m: Manifest = decode(&bounded(&asset(root, "project.json")?, LIMIT)?)?;
        let title = m.title.trim();
        if m.version != 1
            || title.is_empty()
            || title.len() > 180
            || title.chars().any(char::is_control)
        {
            return Err("Unsupported version or invalid title".into());
        }
        let source = asset(root, &m.source)?;
        let ext = source
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let video = match (m.kind.as_str(), ext.as_str()) {
            ("video", "mp4" | "mkv" | "webm") if m.textures.is_empty() => true,
            ("shader", "hlsl") if m.textures.len() <= 4 => false,
            _ => return Err("Unsupported type, source or texture count".into()),
        };
        let fit = match m.fit.as_deref().unwrap_or("fill") {
            "fill" => Fit::Fill,
            "fit" => Fit::Fit,
            "center" => Fit::Center,
            "stretch" => Fit::Stretch,
            _ => return Err("Unknown fit".into()),
        };
        let display = Display {
            enabled: true,
            fit,
            fps: m.fps_cap.unwrap_or(30),
            scale: m.render_scale.unwrap_or(1.),
        };
        display.validate()?;
        let image = |name: &String| {
            let p = asset(root, name)?;
            if !matches!(
                p.extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .as_str(),
                "png" | "jpeg" | "jpg"
            ) {
                return Err("Expected PNG or JPEG".into());
            }
            Ok(p)
        };
        Ok(Self {
            title: title.into(),
            source,
            video,
            display,
            preview: m.preview.as_ref().map(image).transpose()?,
            textures: m.textures.iter().map(image).collect::<Result<_>>()?,
        })
    }
}

pub fn valid_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub title: String,
    pub video: Option<PathBuf>,
    pub display: Display,
    pub textures: usize,
}
impl Entry {
    pub fn read(dir: &Path) -> Result<Self> {
        let item: Self = decode(&bounded(&dir.join("entry.json"), LIMIT)?)?;
        item.display.validate()?;
        if item.title.is_empty()
            || item.textures > 4
            || item
                .video
                .as_ref()
                .is_some_and(|p| !crate::config::local(p, &["mp4", "mkv", "webm"]))
        {
            return Err("Invalid library entry".into());
        }
        Ok(item)
    }
    pub fn ready(&self, dir: &Path) -> bool {
        dir.join("preview.png").is_file()
            && match self.video.as_ref() {
                Some(v) => v.is_file(),
                None => {
                    dir.join("main.cso").is_file()
                        && (0..self.textures).all(|i| dir.join(format!("{i}.rgba")).is_file())
                }
            }
    }
}
