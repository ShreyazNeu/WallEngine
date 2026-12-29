#![windows_subsystem = "windows"]
mod browse;
mod import;
mod theme;
use theme::colors;
use wallengine_core::preferences::{Preferences, Wallpaper};
mod library;
use eframe::egui::*;
use std::{path::PathBuf, sync::mpsc};
use wallengine_core::{
    config::{Action, Activity, Config, Reply, Snapshot},
    layout::Fit,
};
use wallengine_platform_win::control;
const AURORA: &[u8] = include_bytes!("../../renderers/shaders/aurora.png");

// The host owns the single manager window. Only its child initializes egui.
fn launch(check: bool) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let mut host = exe.with_file_name("WallEngine.Host.exe");
    if !host.is_file() {
        // Cargo crate names cannot contain a dot.
        host = exe.with_file_name("wallengine-host.exe");
    }
    let mut command = std::process::Command::new(host);
    if check {
        command.args(["--manager-check", "--offscreen"]);
    }
    command.arg("--settings").spawn()?;
    Ok(())
}

fn main() -> eframe::Result {
    if let Some(path) = std::env::args_os()
        .nth(2)
        .filter(|_| std::env::args().nth(1).as_deref() == Some("--import-check"))
    {
        match import::root(true).and_then(|dir| import::prepare(&PathBuf::from(path), &dir, false))
        {
            Ok(key) => println!("{key}"),
            Err(e) => {
                println!("Import failed: {e}");
                std::process::exit(1)
            }
        }
        return Ok(());
    }
    let check = std::env::args().any(|a| a == "--manager-check");
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new("--manager")) {
        if let Err(error) = launch(check) {
            if !check {
                wallengine_platform_win::desktop::warning(&format!(
                    "Could not start WallEngine.Host.exe. Extract both executables into the same folder.\n\n{error}"
                ));
            }
            std::process::exit(1);
        }
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_icon(theme::icon())
            .with_inner_size([1050., 660.])
            .with_min_inner_size([780., 490.]),
        ..Default::default()
    };
    eframe::run_native(
        "WallEngine",
        options,
        Box::new(move |cc| Ok(Box::new(Manager::new(&cc.egui_ctx, check)))),
    )
}

fn label(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    let label = RichText::new(text).size(size).color(color);
    if size >= 16. {
        label.family(FontFamily::Name("title".into()))
    } else {
        label
    }
}
fn section(ui: &mut Ui, text: &str) {
    ui.label(label(text, 16., colors(ui).text).strong());
    ui.add_space(1.);
}
fn tag(ui: &mut Ui, text: &str) {
    ui.label(label(text, 12., colors(ui).muted));
}
fn button(ui: &mut Ui, text: &str, width: f32, primary: bool) -> Response {
    let (fill, fg) = if primary {
        (colors(ui).text, colors(ui).bg)
    } else {
        (colors(ui).soft, colors(ui).text)
    };
    let response = ui.add_sized(
        [width, 34.],
        Button::new(label(text, 14., fg).strong())
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(8),
    );
    theme::highlight(ui, &response);
    response
}
fn tile(ui: &Ui) -> Frame {
    Frame::new()
        .fill(colors(ui).panel)
        .corner_radius(14)
        .inner_margin(18)
        .stroke(Stroke::new(1.0_f32, colors(ui).edge))
}
fn display_tile(ui: &Ui) -> Frame {
    if ui.ctx().screen_rect().height() < 520. {
        tile(ui).inner_margin(Margin::symmetric(14, 12))
    } else {
        tile(ui)
    }
}
fn texture(ctx: &Context, bytes: &[u8]) -> Option<TextureHandle> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > 1280 || img.height() > 720 {
        img.thumbnail(1280, 720)
    } else {
        img
    }
    .into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(ctx.load_texture(
        "wallpaper",
        ColorImage::from_rgba_unmultiplied(size, img.as_raw()),
        TextureOptions::LINEAR,
    ))
}
struct Manager {
    logo: TextureHandle,
    prefs: Preferences,
    folder: browse::Folder,
    library: library::Library,
    check: bool,
    data: Option<Snapshot>,
    draft: Config,
    selected: Option<String>,
    page: usize,
    aurora: Option<TextureHandle>,
    poster: Option<TextureHandle>,
    path: Option<PathBuf>,
    status: String,
    error: bool,
    pending: Option<mpsc::Receiver<(Reply, bool)>>,
    refresh: mpsc::Receiver<()>,
    background_read: bool,
}
impl Manager {
    fn new(ctx: &Context, check: bool) -> Self {
        let prefs = browse::load(check);
        theme::fonts(ctx);
        theme::apply(ctx, prefs.light);
        let (wake, refresh) = mpsc::sync_channel(1);
        let repaint = ctx.clone();
        let _ = control::watch_status(move || {
            if wake.try_send(()).is_ok() {
                repaint.request_repaint();
            }
        });
        let mut app = Self {
            logo: ctx.load_texture(
                "robot",
                ColorImage::from_rgba_unmultiplied([128, 128], &theme::icon().rgba),
                TextureOptions::LINEAR,
            ),
            prefs,
            folder: Default::default(),
            library: library::Library::default(),
            check,
            data: None,
            draft: Config::default(),
            selected: None,
            page: 0,
            aurora: texture(ctx, AURORA),
            poster: None,
            path: None,
            status: "Connecting…".into(),
            error: false,
            pending: None,
            refresh,
            background_read: false,
        };
        app.reload(ctx);
        app.request(ctx, Action::Read);
        app
    }
    fn request(&mut self, ctx: &Context, action: Action) {
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let ctx = ctx.clone();
        let check = self.check;
        std::thread::spawn(move || {
            let saved = matches!(action, Action::Apply { .. });
            let reply = control::call(action, check);
            let _ = tx.send((reply, saved));
            ctx.request_repaint();
        });
    }
    fn update_poster(&mut self, ctx: &Context, data: &Snapshot) {
        let path = data
            .preview
            .as_ref()
            .filter(|_| data.config.video.is_some());
        if self.path.as_ref() == path {
            return;
        }
        self.poster = path
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| texture(ctx, &b));
        // The file can still be in progress on the first read. Retry on Ready.
        self.path = path.filter(|_| self.poster.is_some()).cloned();
    }

    fn receive(&mut self, ctx: &Context) {
        let Some(Ok((reply, saved))) = self.pending.as_ref().map(|rx| rx.try_recv()) else {
            return;
        };
        self.pending = None;
        if std::mem::take(&mut self.background_read)
            && let Some(current) = &mut self.data
        {
            // A passive refresh must never replace the editor's draft, revision
            // or validation message, even if the host switched configurations.
            if let Ok(update) = reply {
                refresh_display_status(current, &update, &mut self.selected);
                if current.revision == update.revision
                    && current.config.video == update.config.video
                {
                    current.preview = update.preview.clone();
                    self.update_poster(ctx, &update);
                }
            }
            return;
        }
        self.error = reply.is_err();
        match reply {
            Ok(data) => {
                if saved
                    || self
                        .data
                        .as_ref()
                        .is_none_or(|old| old.config == self.draft || old.revision != data.revision)
                {
                    self.draft = data.config.clone();
                }
                retain_display(&data, &mut self.selected);
                self.update_poster(ctx, &data);
                self.status = if saved {
                    "Settings saved".into()
                } else {
                    String::new()
                };
                if saved && let Some(old) = &self.data {
                    self.prefs.applied(&old.config, &data.config);
                    self.persist();
                }
                self.data = Some(data);
            }
            Err(e) => self.status = format!("Host: {e}"),
        }
    }
    fn sidebar(&mut self, ctx: &Context) {
        SidePanel::left("navigation")
            .resizable(false)
            .exact_width(200.)
            .frame(
                Frame::new()
                    .fill(ctx.style().visuals.window_fill)
                    .inner_margin(Margin::symmetric(14, 22)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.image((self.logo.id(), vec2(42., 42.)));
                    ui.label(label("WallEngine", 18., colors(ui).text).strong());
                });
                let compact = ui.available_height() < 410.;
                ui.add_space(if compact { 12. } else { 30. });
                for (i, title) in ["Wallpaper", "Displays", "Settings", "Library", "Recent"]
                    .iter()
                    .enumerate()
                {
                    let active = self.page == i;
                    let res = theme::navigation(ui, i, title, active, compact);
                    if res.clicked() {
                        self.page = i;
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    if button(ui, "Refresh status", ui.available_width(), false).clicked() {
                        self.request(ctx, Action::Read);
                    }
                    if let Some(d) = &self.data {
                        tag(
                            ui,
                            &format!("{:.1} MB private RAM", d.private_bytes as f64 / 1e6),
                        );
                        let status = playback_label(d.manual, !d.running.is_empty(), d.activity);
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(9., 9.), Sense::hover());
                            ui.painter().circle_filled(
                                r.center(),
                                4.,
                                if status == "Playing" {
                                    colors(ui).text
                                } else {
                                    colors(ui).muted
                                },
                            );
                            ui.label(label(status, 14., colors(ui).text).strong());
                        });
                        ui.separator();
                    }
                });
            });
    }
    fn wallpaper(&mut self, ui: &mut Ui) {
        let image = if self.current().is_some() {
            self.project_image()
        } else if self.draft.video.is_none() {
            self.aurora.as_ref()
        } else if self.data.as_ref().and_then(|d| d.config.video.as_ref())
            == self.draft.video.as_ref()
        {
            self.poster.as_ref()
        } else {
            None
        };
        let width = ui.available_width();
        let size = vec2(width, width * 9. / 16.);
        if let Some(t) = image {
            ui.add(
                Image::new((t.id(), size))
                    .corner_radius(14)
                    .fit_to_exact_size(size),
            );
        } else {
            let (r, _) = ui.allocate_exact_size(size, Sense::hover());
            ui.painter().rect_filled(r, 14., colors(ui).soft);
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                "Preview available after playback starts",
                FontId::proportional(13.),
                colors(ui).muted,
            );
        }
        ui.add_space(2.);
        let title = self
            .draft
            .video
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy())
            .unwrap_or("Aurora".into());
        let title = self
            .current()
            .map_or(title.as_ref(), |c| c.entry.title.as_str());
        ui.add(Label::new(label(title, 21., colors(ui).text).strong()).truncate())
            .on_hover_text(title);
        tag(
            ui,
            match (self.current().is_some(), self.is_video()) {
                (true, true) => "Library video   /   libmpv",
                (true, false) => "Library shader   /   Direct3D 11",
                (false, true) => "Local video   /   libmpv",
                (false, false) => "Built-in shader   /   Direct3D 11",
            },
        );
        ui.add_space(8.);
        ui.separator();
        let compact = width < 280.;
        ui.horizontal_wrapped(|ui| {
            let action_width = ((width - ui.spacing().item_spacing.x) / 2.).min(142.);
            if self.selected.is_some() {
                if button(ui, "Browse library", action_width, false).clicked() {
                    self.page = 3;
                }
                if button(ui, "Global settings", action_width, false).clicked() {
                    self.selected = None;
                }
                return;
            }
            if let Some(t) = &self.aurora {
                let b = Button::image_and_text(
                    Image::new((
                        t.id(),
                        if compact {
                            vec2(40., 23.)
                        } else {
                            vec2(58., 33.)
                        },
                    ))
                    .corner_radius(5),
                    "Aurora",
                )
                .selected(self.draft.video.is_none() && self.current().is_none())
                .corner_radius(8);
                if ui.add_sized([action_width, 46.], b).clicked() {
                    self.draft.project = None;
                    self.selected = None;
                    self.draft.video = None;
                    self.draft.preview = None;
                }
            }
            if ui
                .add_sized(
                    [action_width, 46.],
                    Button::new("+ Open video").corner_radius(8),
                )
                .clicked()
                && let Some(file) = control::choose_video()
            {
                self.draft.project = None;
                self.selected = None;
                self.draft.video = Some(file);
                self.draft.preview = None;
            }
        });
    }
    fn output(&mut self, ui: &mut Ui) {
        let video = self.is_video();
        let Some(data) = &self.data else {
            return;
        };
        let short = ui.ctx().screen_rect().height() < 520.;
        display_tile(ui).show(ui, |ui| {
            if short {
                ui.spacing_mut().item_spacing.y = 4.;
                ui.spacing_mut().button_padding.y = 4.;
            }
            ui.set_min_width(ui.available_width());
            section(ui, "Output");
            let name = self
                .selected
                .as_ref()
                .and_then(|id| data.monitors.iter().position(|m| &m.id == id))
                .map_or("All displays".to_string(), |i| format!("Display {}", i + 1));
            ComboBox::from_id_salt("target")
                .width(ui.available_width())
                .selected_text(name)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.selected, None, "All displays");
                    for (i, m) in data.monitors.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.selected,
                            Some(m.id.clone()),
                            format!(
                                "Display {}  ·  {} × {}",
                                i + 1,
                                m.bounds.width,
                                m.bounds.height
                            ),
                        );
                    }
                });
            if let Some(id) = &self.selected {
                let mut inherit = !self.draft.displays.contains_key(id);
                if theme::toggle(ui, &mut inherit, "Use global settings").changed() {
                    if inherit {
                        self.draft.displays.remove(id);
                    } else {
                        self.draft
                            .displays
                            .insert(id.clone(), self.draft.defaults.clone());
                    }
                }
            } else {
                tag(ui, "Defaults for linked displays");
            }
            ui.separator();

            let override_display = self
                .selected
                .as_ref()
                .and_then(|id| self.draft.displays.get_mut(id));
            let editable = self.selected.is_none() || override_display.is_some();
            let d = override_display.unwrap_or(&mut self.draft.defaults);
            ui.add_enabled_ui(editable, |ui| {
                theme::toggle(ui, &mut d.enabled, "Enable live wallpaper");
                ui.add_space(4.);
                tag(ui, "Frame limit");
                ui.horizontal_wrapped(|ui| {
                    for fps in [24, 30, 60] {
                        theme::choice(ui, &mut d.fps, fps, &fps.to_string());
                    }
                    ui.add(DragValue::new(&mut d.fps).range(1..=240).suffix(" fps"));
                });
                tag(ui, "Render scale");
                ui.spacing_mut().slider_width = (ui.available_width() - 65.).max(90.);
                let mut scale = d.scale * 100.;
                if ui
                    .add(Slider::new(&mut scale, 1.0..=100.).suffix("%").integer())
                    .changed()
                {
                    d.scale = scale / 100.;
                }
                if video {
                    tag(ui, "Video fit");
                    ComboBox::from_id_salt("fit")
                        .width(ui.available_width())
                        .selected_text(format!("{:?}", d.fit))
                        .show_ui(ui, |ui| {
                            for fit in [Fit::Fill, Fit::Fit, Fit::Stretch, Fit::Center] {
                                ui.selectable_value(&mut d.fit, fit, format!("{fit:?}"));
                            }
                        });
                    if d.scale < 1. {
                        tag(ui, "Scaling video uses CPU copy-back.");
                    }
                } else {
                    tag(ui, "Lower the scale to reduce shader load.");
                }
            });
        });
    }
    fn displays(&mut self, ui: &mut Ui) {
        let Some(d) = &self.data else { return };
        for (i, m) in d.monitors.iter().enumerate() {
            display_tile(ui).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                section(ui, &format!("Display {}", i + 1));
                tag(
                    ui,
                    &format!(
                        "{} × {}   ·   {}%   ·   {}",
                        m.bounds.width,
                        m.bounds.height,
                        m.dpi * 100 / 96,
                        if !d.config.display(&m.id).enabled {
                            "Disabled"
                        } else if d.manual {
                            "Paused"
                        } else if d.running.contains(&m.id) {
                            "Playing"
                        } else {
                            "Idle"
                        }
                    ),
                );
                let setting = self.draft.display(&m.id);
                ui.label(format!(
                    "{} fps limit    ·    {:.0}% render scale",
                    setting.fps,
                    setting.scale * 100.
                ));
                if button(ui, "Edit output", 118., false).clicked() {
                    self.selected = Some(m.id.clone());
                    self.page = 0;
                }
            });
        }
    }
    fn preferences(&mut self, ui: &mut Ui) {
        tile(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            section(ui, "Appearance");
            let mut light = self.prefs.light;
            ui.horizontal(|ui| {
                theme::choice(ui, &mut light, false, "Dark");
                theme::choice(ui, &mut light, true, "Light");
                tag(ui, "Saved immediately");
            });
            if light != self.prefs.light {
                self.prefs.light = light;
                theme::apply(ui.ctx(), light);
                self.persist();
            }
            ui.separator();
            self.folder_controls(ui);
            ui.separator();
            section(ui, "Startup");
            theme::toggle(
                ui,
                &mut self.draft.autostart,
                "Start WallEngine when I sign in",
            );
            tag(
                ui,
                "The wallpaper runs in the tray. The manager stays closed.",
            );
            ui.separator();
            section(ui, "Video decoding");
            theme::toggle(
                ui,
                &mut self.draft.software,
                "Allow software decoding if hardware is unavailable",
            );
            tag(ui, "This can increase CPU and battery use.");
            ui.separator();
            section(ui, "Keyboard shortcuts");
            ui.label("Ctrl + Alt + P     Pause or resume");
            ui.label("Ctrl + Alt + Q     Exit and restore the Windows wallpaper");
            ui.collapsing("Font licenses", |ui| {
                ui.label(include_str!("../assets/montserrat-OFL.txt"));
                ui.label(include_str!("../assets/dmsans-OFL.txt"));
            });
        });
    }
}
fn retain_display(data: &Snapshot, selected: &mut Option<String>) {
    if selected
        .as_ref()
        .is_some_and(|id| !data.monitors.iter().any(|m| m.id == *id))
    {
        *selected = None;
    }
}

fn refresh_display_status(
    current: &mut Snapshot,
    update: &Snapshot,
    selected: &mut Option<String>,
) {
    current.monitors.clone_from(&update.monitors);
    retain_display(current, selected);
    current.activity = update.activity;
    current.running.clone_from(&update.running);
    current.manual = update.manual;
    current.private_bytes = update.private_bytes;
}

fn playback_label(manual: bool, playing: bool, activity: Activity) -> &'static str {
    match activity {
        _ if playing && !manual => "Playing",
        Activity::Releasing => "Releasing memory",
        _ if manual => "Paused",
        Activity::Held => "Paused · ready",
        Activity::Starting => "Starting",
        Activity::Idle => "Standby",
    }
}

impl eframe::App for Manager {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.receive(ctx);
        if self.pending.is_none() && self.refresh.try_recv().is_ok() {
            self.background_read = true;
            self.request(ctx, Action::Read);
        }
        self.finish_import(ctx);
        self.sidebar(ctx);
        let dirty = self.data.as_ref().is_some_and(|d| d.config != self.draft);
        TopBottomPanel::bottom("actions")
            .frame(
                Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(Margin::symmetric(24, 13)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled_ui(
                            dirty && self.pending.is_none() && self.library.pending.is_none(),
                            |ui| {
                                if button(ui, "Apply changes", 142., true).clicked()
                                    && let Some(d) = &self.data
                                {
                                    self.request(
                                        ctx,
                                        Action::Apply {
                                            revision: d.revision,
                                            config: self.draft.clone(),
                                        },
                                    );
                                }
                                if button(ui, "Revert", 80., false).clicked()
                                    && let Some(d) = &self.data
                                {
                                    self.draft = d.config.clone();
                                    self.status.clear();
                                    self.error = false;
                                }
                            },
                        );
                        let message = if self.library.pending.is_some() {
                            "Preparing project…"
                        } else if self.pending.is_some() && !self.background_read {
                            "Connecting…"
                        } else if self.error {
                            &self.status
                        } else if dirty {
                            "Unsaved changes"
                        } else {
                            &self.status
                        };
                        let text = if self.error && message == self.status {
                            label(
                                format!("Error · {message}"),
                                13.,
                                ui.visuals().error_fg_color,
                            )
                            .strong()
                        } else {
                            label(message, 13., colors(ui).muted)
                        };
                        ui.add(Label::new(text).truncate()).on_hover_text(message);
                    });
                });
            });
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(Margin::symmetric(24, 18)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        label(
                            ["Wallpaper", "Displays", "Settings", "Library", "Recent"][self.page],
                            25.,
                            colors(ui).text,
                        )
                        .strong(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(d) = &self.data
                            && ui
                                .add_enabled_ui(self.pending.is_none(), |ui| {
                                    button(
                                        ui,
                                        if d.manual { "Resume" } else { "Pause" },
                                        95.,
                                        false,
                                    )
                                })
                                .inner
                                .clicked()
                        {
                            self.request(ctx, Action::Toggle);
                        }
                    });
                });
                ui.add_space(12.);
                ScrollArea::vertical()
                    .id_salt(self.page)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.data.is_none() {
                            ui.label("Reopen WallEngine.exe to reconnect.");
                            return;
                        }
                        ui.add_enabled_ui(
                            (self.pending.is_none() || self.background_read)
                                && self.library.pending.is_none(),
                            |ui| {
                                if self.page == 4 {
                                    self.recent(ui);
                                    return;
                                }
                                if self.page == 3 {
                                    self.library_page(ui);
                                    return;
                                }
                                if self.page == 2 {
                                    self.preferences(ui);
                                    return;
                                }
                                let w = ui.available_width();
                                let side = (w * 0.34).clamp(252., 290.);
                                ui.horizontal_top(|ui| {
                                    ui.allocate_ui_with_layout(
                                        vec2(w - side - 18., 0.),
                                        Layout::top_down(Align::Min),
                                        |ui| {
                                            if self.page == 0 {
                                                self.wallpaper(ui);
                                            } else {
                                                self.displays(ui);
                                            }
                                        },
                                    );
                                    ui.add_space(10.);
                                    ui.allocate_ui_with_layout(
                                        vec2(side, 0.),
                                        Layout::top_down(Align::Min),
                                        |ui| self.output(ui),
                                    );
                                });
                            },
                        );
                    });
            });
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;
    #[test]
    fn passive_refresh_follows_displays_without_rebasing_edits() {
        use wallengine_core::layout::{Monitor, Rect};
        let mut current = Snapshot {
            config: Config::default(),
            monitors: vec![Monitor {
                id: "panel".into(),
                bounds: Rect {
                    x: 0,
                    y: 0,
                    width: 2560,
                    height: 1440,
                },
                dpi: 192,
            }],
            running: vec!["panel".into()],
            manual: false,
            activity: Activity::Idle,
            preview: None,
            private_bytes: 0,
            revision: 1,
        };
        let mut selected = Some("panel".to_owned());
        let mut next = current.clone();
        next.monitors[0].dpi = 144;
        next.config.defaults.fps = 60;
        next.revision = 2;
        next.running.clear();
        next.manual = true;
        refresh_display_status(&mut current, &next, &mut selected);
        assert_eq!(current.monitors[0].dpi, 144);
        assert_eq!(selected.as_deref(), Some("panel"));
        assert!(current.manual && current.running.is_empty());
        assert_eq!(current.revision, 1);
        assert_eq!(current.config, Config::default());
        next.monitors[0].id = "external".into();
        refresh_display_status(&mut current, &next, &mut selected);
        assert!(selected.is_none());
    }
    #[test]
    fn coverage_and_release_are_distinct_from_idle() {
        assert_eq!(
            playback_label(false, false, Activity::Held),
            "Paused · ready"
        );
        assert_eq!(
            playback_label(false, false, Activity::Releasing),
            "Releasing memory"
        );
        assert_eq!(playback_label(false, false, Activity::Idle), "Standby");
        assert_eq!(playback_label(false, true, Activity::Held), "Playing");
        assert_eq!(playback_label(true, false, Activity::Idle), "Paused");
    }
}
