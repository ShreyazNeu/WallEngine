use super::*;
use std::fs;
use wallengine_core::project::{Entry, valid_key};

pub(super) struct Card {
    pub key: String,
    pub entry: Entry,
    thumb: Option<TextureHandle>,
    origin: Option<String>,
    modified: Option<std::time::SystemTime>,
}
#[derive(Default)]
pub(super) struct Library {
    pub cards: Vec<Card>,
    pub pending: Option<mpsc::Receiver<Result<String, String>>>,
    preview: Option<(String, TextureHandle)>,
}
impl Manager {
    pub(super) fn reload(&mut self, ctx: &Context) {
        let Ok(root) = import::root(self.check) else {
            return;
        };
        let Ok(files) = fs::read_dir(root) else {
            return;
        };
        self.library.cards = files
            .flatten()
            .filter_map(|file| {
                let key = file.file_name().into_string().ok()?;
                if !valid_key(&key) {
                    return None;
                }
                let entry = Entry::read(&file.path()).ok()?;
                let thumb = fs::read(file.path().join("thumb.png"))
                    .ok()
                    .and_then(|b| texture(ctx, &b));
                let origin = fs::read_to_string(file.path().join("origin.txt")).ok();
                let modified = file
                    .path()
                    .join("entry.json")
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok();
                Some(Card {
                    key,
                    entry,
                    thumb,
                    origin,
                    modified,
                })
            })
            .collect();
        self.library
            .cards
            .sort_by(|a, b| b.modified.cmp(&a.modified).then(a.key.cmp(&b.key)));
    }
    pub(super) fn current(&self) -> Option<&Card> {
        let key = self
            .draft
            .selection(self.selected.as_deref().unwrap_or(""))?;
        self.library.cards.iter().find(|c| c.key == key)
    }
    pub(super) fn is_video(&self) -> bool {
        self.current()
            .map_or(self.draft.video.is_some(), |c| c.entry.video.is_some())
    }
    pub(super) fn select(&mut self, key: String) {
        let Some(card) = self.library.cards.iter().find(|c| c.key == key) else {
            return;
        };
        if let Some(id) = &self.selected {
            self.draft
                .displays
                .entry(id.clone())
                .or_insert_with(|| card.entry.display.clone());
            self.draft.projects.insert(id.clone(), key);
        } else {
            self.draft.project = Some(key);
            self.draft.video = None;
            self.draft.preview = None;
            self.draft.defaults = card.entry.display.clone();
        }
        self.status.clear();
        self.error = false;
        self.page = 0;
    }
    pub(super) fn finish_import(&mut self, ctx: &Context) {
        if let Some(Ok(result)) = self.library.pending.as_ref().map(|rx| rx.try_recv()) {
            self.library.pending = None;
            match result {
                Ok(key) => {
                    self.reload(ctx);
                    self.select(key);
                }
                Err(e) => {
                    self.error = true;
                    self.status = e;
                }
            }
        }
        let key = self.current().map(|c| c.key.clone());
        if key.as_ref() != self.library.preview.as_ref().map(|(k, _)| k) {
            self.library.preview = key.and_then(|k| {
                let bytes =
                    fs::read(import::root(self.check).ok()?.join(&k).join("preview.png")).ok()?;
                Some((k, texture(ctx, &bytes)?))
            });
        }
    }
    pub(super) fn project_image(&self) -> Option<&TextureHandle> {
        self.library.preview.as_ref().map(|(_, image)| image)
    }
    pub(super) fn library_page(&mut self, ui: &mut Ui) {
        let Some(data) = &self.data else { return };
        let mut import = None;
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("library-target")
                .width(168.)
                .selected_text(
                    self.selected
                        .as_ref()
                        .and_then(|id| data.monitors.iter().position(|m| &m.id == id))
                        .map_or("All displays".into(), |i| format!("Display {}", i + 1)),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.selected, None, "All displays");
                    for (i, m) in data.monitors.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.selected,
                            Some(m.id.clone()),
                            format!("Display {}", i + 1),
                        );
                    }
                });
            if let Some(id) = &self.selected
                && self.draft.projects.contains_key(id)
                && button(ui, "Use global wallpaper", 166., false).clicked()
            {
                self.draft.projects.remove(id);
            }
            if self.library.pending.is_some() {
                ui.label("Preparing preview…");
            } else if button(ui, "+  Import project", 155., true).clicked()
                && let Some(path) = control::choose_project()
            {
                import = Some(path);
            }
        });
        if let Some(path) = import {
            self.start_import(ui.ctx(), path);
        }
        self.folder_page(ui);
        self.cards(ui);
    }
    pub(super) fn start_import(&mut self, ctx: &Context, path: PathBuf) {
        let (tx, rx) = mpsc::channel();
        self.library.pending = Some(rx);
        let check = self.check;
        let software = self.draft.software;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = import::root(check).and_then(|dir| import::prepare(&path, &dir, software));
            let _ = tx.send(result.map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
    }
    fn cards(&mut self, ui: &mut Ui) {
        ui.add_space(8.);
        if self.library.cards.is_empty() {
            tile(ui).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                section(ui, "Your wallpaper library");
                ui.label(
                    "Import a local project.json to add a video or single-pass HLSL wallpaper.",
                );
                tag(
                    ui,
                    "Choose a display, preview the result, then apply your changes.",
                );
            });
            return;
        }
        let cols = (ui.available_width() / 238.).floor().clamp(2., 5.) as usize;
        let mut selected = None;
        // Keep older cache revisions available to running displays without
        // filling the library with duplicate tiles on every shader edit.
        let mut seen = std::collections::HashSet::new();
        let cards = self
            .library
            .cards
            .iter()
            .filter(|c| c.origin.as_ref().is_none_or(|path| seen.insert(path)))
            .collect::<Vec<_>>();
        for row in cards.chunks(cols) {
            ui.columns(cols, |columns| {
                for (card, ui) in row.iter().zip(columns) {
                    ui.push_id(&card.key, |ui| {
                        let current = self.current().is_some_and(|c| c.key == card.key);
                        tile(ui)
                            .stroke(Stroke::new(
                                1_f32,
                                if current {
                                    colors(ui).text
                                } else {
                                    colors(ui).edge
                                },
                            ))
                            .show(ui, |ui| {
                                let w = ui.available_width();
                                if let Some(t) = &card.thumb {
                                    let size = vec2(w, w * 9. / 16.);
                                    if ui
                                        .add(
                                            Image::new((t.id(), size))
                                                .corner_radius(8)
                                                .sense(Sense::click()),
                                        )
                                        .clicked()
                                    {
                                        selected = Some(card.key.clone())
                                    }
                                }
                                ui.add(
                                    Label::new(label(&card.entry.title, 16., colors(ui).text))
                                        .truncate(),
                                )
                                .on_hover_text(&card.entry.title);
                                tag(
                                    ui,
                                    &format!(
                                        "{}   /   {} fps",
                                        if card.entry.video.is_some() {
                                            "Video"
                                        } else {
                                            "Shader"
                                        },
                                        card.entry.display.fps
                                    ),
                                );
                                if button(
                                    ui,
                                    if current { "Selected" } else { "Preview" },
                                    w,
                                    current,
                                )
                                .clicked()
                                {
                                    selected = Some(card.key.clone())
                                }
                            });
                    });
                }
            });
        }
        if let Some(key) = selected {
            self.select(key);
        }
    }
}
