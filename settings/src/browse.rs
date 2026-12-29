use super::*;
use std::{fs, os::windows::fs::MetadataExt, path::Path};
use wallengine_core::{
    config::{LIMIT, decode, encode},
    preferences::video_path,
    project::bounded,
};

fn file(check: bool) -> Result<PathBuf, String> {
    let mut path = import::root(check).map_err(|e| e.to_string())?;
    path.set_file_name("manager.json");
    Ok(path)
}
pub fn load(check: bool) -> Preferences {
    file(check)
        .and_then(|path| bounded(&path, LIMIT))
        .and_then(|data| decode(&data))
        .unwrap_or_default()
}
fn save(check: bool, prefs: &Preferences) -> Result<(), String> {
    let path = file(check)?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(&temp, encode(prefs)?)
        .and_then(|_| fs::rename(temp, path))
        .map_err(|e| e.to_string())
}

#[derive(Default)]
pub struct Folder {
    items: Vec<PathBuf>,
    error: Option<String>,
    pending: Option<mpsc::Receiver<Result<Vec<PathBuf>, String>>>,
    scanned: bool,
}
const REPARSE_POINT: u32 = windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT.0;
fn regular(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_file() && m.file_attributes() & REPARSE_POINT == 0)
}
fn scan(root: &Path) -> Result<Vec<PathBuf>, String> {
    if !root.is_absolute()
        || !matches!(root.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
    {
        return Err("Choose a local drive folder.".into());
    }
    let mut items = vec![];
    for entry in fs::read_dir(root).map_err(|e| e.to_string())?.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if meta.file_attributes() & REPARSE_POINT != 0 {
            continue;
        }
        let path = entry.path();
        if meta.is_dir() {
            let project = path.join("project.json");
            if regular(&project) {
                items.push(project)
            }
        } else if meta.is_file()
            && (video_path(&path) || entry.file_name().eq_ignore_ascii_case("project.json"))
        {
            items.push(path)
        }
    }
    items.sort();
    Ok(items)
}
impl Manager {
    pub(super) fn persist(&mut self) {
        if let Err(e) = save(self.check, &self.prefs) {
            self.error = true;
            self.status = format!("Manager preferences could not be saved. {e}");
        }
    }
    fn scan_folder(&mut self, ctx: &Context) {
        let Some(root) = self.prefs.folder.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.folder = Folder {
            pending: Some(rx),
            scanned: true,
            ..Default::default()
        };
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(scan(&root));
            ctx.request_repaint();
        });
    }
    pub(super) fn folder_controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(label("Wallpaper folder", 16., colors(ui).text).strong());
            if button(ui, "Choose folder", 122., false).clicked() {
                match control::choose_folder() {
                    Ok(Some(root)) => {
                        self.prefs.folder = Some(root);
                        self.persist();
                        self.scan_folder(ui.ctx());
                        self.page = 3;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        self.error = true;
                        self.status = e.to_string();
                    }
                }
            }
            if self.prefs.folder.is_some() {
                if self.page == 3 && button(ui, "Refresh", 82., false).clicked() {
                    self.scan_folder(ui.ctx())
                }
                if button(ui, "Forget", 74., false)
                    .on_hover_text("Remove the shortcut and keep every file")
                    .clicked()
                {
                    self.prefs.folder = None;
                    self.folder = Folder::default();
                    self.persist();
                }
            }
        });
        if let Some(path) = &self.prefs.folder {
            let path = path.display().to_string();
            ui.add(Label::new(label(&path, 13., colors(ui).muted)).truncate())
                .on_hover_text(path);
        } else {
            tag(ui, "Browse MP4, WebM, MKV and project folders in Library.");
        }
    }
    pub(super) fn folder_page(&mut self, ui: &mut Ui) {
        ui.separator();
        self.folder_controls(ui);
        if self.prefs.folder.is_none() {
            return;
        }
        if !self.folder.scanned {
            self.scan_folder(ui.ctx())
        }
        if let Some(rx) = &self.folder.pending {
            match rx.try_recv() {
                Ok(result) => {
                    self.folder.pending = None;
                    match result {
                        Ok(items) => self.folder.items = items,
                        Err(e) => self.folder.error = Some(e),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    tag(ui, "Reading folder…");
                    return;
                }
                Err(_) => {
                    self.folder.pending = None;
                    self.folder.error = Some("Refresh to retry.".into());
                }
            }
        }
        if let Some(e) = &self.folder.error {
            ui.label(e);
        } else if self.folder.items.is_empty() {
            tag(ui, "No supported videos or projects found.");
        } else {
            let mut pick = None;
            ScrollArea::vertical()
                .id_salt("files")
                .auto_shrink([false, true])
                .max_height(160.)
                .show_rows(ui, 34., self.folder.items.len(), |ui, range| {
                    for i in range {
                        let path = &self.folder.items[i];
                        let video = video_path(path);
                        let name = if video {
                            path.as_path()
                        } else {
                            path.parent().unwrap_or(path)
                        };
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                let b = ui
                                    .add_enabled_ui(!video || self.selected.is_none(), |ui| {
                                        button(
                                            ui,
                                            if video { "Select" } else { "Import" },
                                            86.,
                                            false,
                                        )
                                    })
                                    .inner;
                                if b.on_disabled_hover_text(
                                    "Select All displays for a standalone video",
                                )
                                .clicked()
                                {
                                    pick = Some(path.clone());
                                }
                                ui.add(
                                    Label::new(
                                        name.file_name().unwrap_or_default().to_string_lossy(),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(path.display().to_string());
                            })
                        });
                    }
                });
            if let Some(path) = pick {
                if video_path(&path) {
                    self.choose(Wallpaper::Video(path))
                } else {
                    self.start_import(ui.ctx(), path)
                }
            }
        }
        ui.separator();
        section(ui, "Imported projects");
    }
    fn choose(&mut self, item: Wallpaper) {
        self.selected = None;
        match item {
            Wallpaper::Project(key) => self.select(key),
            _ => {
                self.draft.project = None;
                self.draft.preview = None;
                self.draft.video = if let Wallpaper::Video(path) = item {
                    Some(path)
                } else {
                    None
                };
                self.page = 0;
                self.error = false;
                self.status.clear();
            }
        }
    }
    pub(super) fn recent(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            tag(
                ui,
                "Select a wallpaper for linked displays, then apply changes.",
            );
            if !self.prefs.recent.is_empty() && button(ui, "Clear history", 116., false).clicked() {
                self.prefs.recent.clear();
                self.persist();
            }
        });
        if self.prefs.recent.is_empty() {
            tile(ui).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                section(ui, "No recent wallpapers");
                tag(ui, "Wallpapers appear here when you apply a new selection.");
            });
            return;
        }
        let mut pick = None;
        for (i, item) in self.prefs.recent.iter().enumerate() {
            let (name, detail, available) = match item {
                Wallpaper::Aurora => ("Aurora".to_owned(), "Built-in shader".to_owned(), true),
                Wallpaper::Video(path) => (
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    path.display().to_string(),
                    video_path(path),
                ),
                Wallpaper::Project(key) => {
                    self.library.cards.iter().find(|c| c.key == *key).map_or(
                        (
                            "Missing project".into(),
                            "Reimport from Library".into(),
                            false,
                        ),
                        |c| (c.entry.title.clone(), "Library project".into(), true),
                    )
                }
            };
            ui.push_id(i, |ui| {
                tile(ui).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled_ui(available, |ui| button(ui, "Select", 88., false))
                            .inner
                            .clicked()
                        {
                            pick = Some(item.clone());
                        }
                        ui.vertical(|ui| {
                            ui.set_min_width(ui.available_width());
                            ui.add(Label::new(label(&name, 16., colors(ui).text)).truncate())
                                .on_hover_text(name);
                            ui.add(Label::new(label(&detail, 12., colors(ui).muted)).truncate())
                                .on_hover_text(detail);
                        });
                    });
                });
            });
        }
        if let Some(item) = pick {
            if matches!(&item,Wallpaper::Video(path) if !path.is_file()) {
                self.status = "Video unavailable. Choose a new file in Library.".into();
                self.error = true;
            } else {
                self.choose(item)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_lists_only_media_and_immediate_projects() {
        let root = std::env::temp_dir().join(format!("wallengine-scan-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("scene")).unwrap();
        for f in [
            "clip.MP4",
            "video.mkv",
            "loop.webm",
            "notes.txt",
            "scene/project.json",
            "scene/internal.mp4",
        ] {
            fs::write(root.join(f), []).unwrap();
        }
        let files = scan(&root).unwrap();
        assert_eq!(files.len(), 4);
        assert!(files.contains(&root.join("scene/project.json")));
        assert!(!files.contains(&root.join("scene/internal.mp4")));
        fs::remove_dir_all(root).unwrap();
    }
}
