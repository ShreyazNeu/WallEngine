use eframe::egui::*;
pub fn icon() -> IconData {
    IconData {
        rgba: wallengine_platform_win::manager_icon().to_vec(),
        width: 128,
        height: 128,
    }
}
pub struct Palette {
    pub bg: Color32,
    pub panel: Color32,
    pub soft: Color32,
    pub edge: Color32,
    pub muted: Color32,
    pub text: Color32,
    pub tint: Color32,
}
fn palette(light: bool) -> Palette {
    let [bg, panel, soft, edge, muted, text, tint] = if light {
        [247, 255, 237, 216, 87, 20, 224]
    } else {
        [10, 21, 36, 53, 174, 248, 55]
    }
    .map(Color32::from_gray);
    Palette {
        bg,
        panel,
        soft,
        edge,
        muted,
        text,
        tint,
    }
}
pub fn colors(ui: &Ui) -> Palette {
    palette(!ui.visuals().dark_mode)
}
pub fn fonts(ctx: &Context) {
    let mut f = FontDefinitions::default();
    for (name, bytes) in [
        ("DM Sans", include_bytes!("../assets/dmsans.ttf").as_slice()),
        (
            "Montserrat",
            include_bytes!("../assets/montserrat.ttf").as_slice(),
        ),
    ] {
        f.font_data
            .insert(name.into(), FontData::from_static(bytes).into());
    }
    let body = f.families.get_mut(&FontFamily::Proportional).unwrap();
    body.insert(0, "DM Sans".into());
    let mut title = body.clone();
    title.insert(0, "Montserrat".into());
    f.families.insert(FontFamily::Name("title".into()), title);
    ctx.set_fonts(f);
}
pub fn apply(ctx: &Context, light: bool) {
    let p = palette(light);
    ctx.set_theme(if light { Theme::Light } else { Theme::Dark });
    let mut v = if light {
        Visuals::light()
    } else {
        Visuals::dark()
    };
    for state in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        state.corner_radius = CornerRadius::same(7);
        state.expansion = 0.;
        state.fg_stroke.color = p.text;
    }
    v.widgets.active.weak_bg_fill = p.tint;
    v.widgets.open.weak_bg_fill = p.tint;
    v.widgets.open.bg_fill = p.soft;
    v.widgets.hovered.bg_fill = p.tint;
    v.panel_fill = p.bg;
    v.error_fg_color = p.text;
    v.window_fill = p.panel;
    v.override_text_color = Some(p.text);
    v.selection.bg_fill = p.tint;
    v.selection.stroke = Stroke::new(1_f32, p.text);
    v.widgets.inactive.bg_fill = p.soft;
    v.widgets.inactive.weak_bg_fill = p.soft;
    v.widgets.hovered.bg_stroke = Stroke::new(1_f32, p.text);
    v.widgets.hovered.weak_bg_fill = p.tint;
    v.widgets.active.bg_fill = p.tint;
    v.widgets.active.bg_stroke = Stroke::new(1_f32, p.text);
    v.slider_trailing_fill = true;
    v.hyperlink_color = p.text;
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.animation_time = if motion_enabled() { 0.14 } else { 0. };
        s.spacing.item_spacing = vec2(8., 8.);
        s.spacing.interact_size.y = 26.;
        s.spacing.button_padding = vec2(10., 6.);
        s.spacing.scroll.floating_width = 3.;
        s.spacing.scroll.floating_allocated_width = 9.;
        s.spacing.scroll.foreground_color = true;
        s.spacing.scroll.dormant_handle_opacity = 0.38;
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(14.));
    });
}

fn motion_enabled() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut enabled = 0i32;
    // SAFETY: this SPI action writes one BOOL into the live, aligned i32.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::from_mut(&mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok()
        && enabled != 0
}

// Only request frames while a control is moving. High-refresh displays do
// not need a full-window redraw on every refresh for a few pixels of travel.
#[derive(Clone, Copy)]
struct Motion {
    from: f32,
    to: f32,
    start: f64,
}

impl Motion {
    fn sample(&mut self, target: f32, now: f64) -> f32 {
        let t = ((now - self.start) / 0.11).clamp(0., 1.) as f32;
        let value = self.to + (self.from - self.to) * (1. - t).powi(2);
        if target != self.to {
            *self = Self {
                from: value,
                to: target,
                start: now,
            };
        }
        value
    }
}

fn transition(ui: &Ui, id: Id, on: bool) -> f32 {
    let target = if on { 1. } else { 0. };
    if ui.style().animation_time == 0. {
        return target;
    }
    let (now, frame) = ui.input(|i| (i.time, i.predicted_dt));
    let value = ui.data_mut(|data| {
        data.get_temp_mut_or_insert_with(id, || Motion {
            from: target,
            to: target,
            start: now,
        })
        .sample(target, now)
    });
    if value != target {
        // egui deducts predicted_dt from delayed repaint requests.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f32(frame + 1. / 60.));
    }
    value
}

#[test]
fn motion_reverses_without_jumping_and_stops() {
    let mut motion = Motion {
        from: 0.,
        to: 0.,
        start: 0.,
    };
    assert_eq!(motion.sample(1., 1.), 0.);
    let mid = motion.sample(1., 1.05);
    assert!(mid > 0. && mid < 1.);
    assert_eq!(motion.sample(0., 1.05), mid);
    assert_eq!(motion.sample(0., 1.2), 0.);
    assert_eq!(motion.sample(0., 5.), 0.);
}
fn focus(ui: &Ui, r: &Response) {
    if r.has_focus() {
        ui.painter().rect_stroke(
            r.rect.expand(2.),
            9,
            Stroke::new(1_f32, colors(ui).text),
            StrokeKind::Outside,
        );
    }
}

pub fn highlight(ui: &Ui, r: &Response) {
    let t = transition(ui, r.id.with("hover"), r.hovered());
    if t > 0. {
        ui.painter().rect_stroke(
            r.rect,
            8,
            Stroke::new(1_f32, colors(ui).muted.gamma_multiply(t)),
            StrokeKind::Inside,
        );
    }
    focus(ui, r);
}

pub fn navigation(ui: &mut Ui, index: usize, title: &str, active: bool, compact: bool) -> Response {
    let p = colors(ui);
    let (rect, r) = ui.allocate_exact_size(
        vec2(ui.available_width(), if compact { 36. } else { 40. }),
        Sense::click(),
    );
    r.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), active, title)
    });
    let selected = transition(ui, r.id.with("selected"), active);
    let hover = transition(ui, r.id.with("hover"), r.hovered());
    let ink = if active {
        p.bg
    } else {
        p.muted.lerp_to_gamma(p.text, hover)
    };
    let painter = ui.painter();
    let fill = if active {
        p.text
    } else {
        p.panel.lerp_to_gamma(p.soft, hover)
    };
    painter.rect_filled(rect.shrink2(vec2(3. * (1. - selected), 0.)), 10, fill);
    let center = rect.left_center() + vec2(23., 0.);
    icon_lines(painter, center, index, Stroke::new(1.5_f32, ink));
    painter.text(
        rect.left_center() + vec2(44., 0.),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(14.),
        ink,
    );
    focus(ui, &r);
    r.on_hover_cursor(CursorIcon::PointingHand)
}

fn icon_lines(p: &Painter, c: Pos2, i: usize, s: Stroke) {
    let at = |x, y| c + vec2(x, y);
    let line = |a, b| {
        p.line_segment([a, b], s);
    };
    let frame = |center, w, h| {
        p.rect_stroke(
            Rect::from_center_size(center, vec2(w, h)),
            2,
            s,
            StrokeKind::Middle,
        );
    };
    match i {
        0 => {
            frame(c, 16., 14.);
            p.circle_filled(at(-3., -2.), 1.4, s.color);
            line(at(-7., 5.), at(-2., 1.));
            line(at(-2., 1.), at(0., 3.));
            line(at(0., 3.), at(4., -1.));
            line(at(4., -1.), at(8., 3.));
        }
        1 => {
            frame(at(0., -2.), 16., 11.);
            line(at(0., 4.), at(0., 7.));
            line(at(-4., 7.), at(4., 7.));
        }
        2 => {
            for (x, y) in [(-3., -5.), (3., 0.), (-2., 5.)] {
                line(at(-8., y), at(x - 2., y));
                p.circle_stroke(at(x, y), 2., s);
                line(at(x + 2., y), at(8., y));
            }
        }
        3 => {
            for x in [-4.5, 4.5] {
                for y in [-4.5, 4.5] {
                    frame(at(x, y), 6., 6.);
                }
            }
        }
        _ => {
            p.circle_stroke(c, 8., s);
            line(c, at(0., -4.5));
            line(c, at(3.5, 2.));
        }
    }
}

pub fn toggle(ui: &mut Ui, checked: &mut bool, text: &str) -> Response {
    let p = colors(ui);
    let galley = ui.painter().layout(
        text.to_owned(),
        TextStyle::Body.resolve(ui.style()),
        p.text,
        (ui.available_width() - 44.).max(1.),
    );
    let (rect, mut r) = ui.allocate_exact_size(
        vec2(galley.size().x + 44., galley.size().y.max(26.)),
        Sense::click(),
    );
    if r.clicked() {
        *checked = !*checked;
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *checked, text));
    let t = transition(ui, r.id.with("checked"), *checked);
    let center = rect.left_center() + vec2(17., 0.);
    let track = Rect::from_center_size(center, vec2(34., 20.));
    ui.painter()
        .rect_filled(track, 10, p.edge.lerp_to_gamma(p.text, t));
    ui.painter().circle_filled(
        center + vec2(14. * t - 7., 0.),
        7.,
        if t >= 0.5 { p.bg } else { p.text },
    );
    ui.painter().galley(
        rect.left_center() + vec2(44., -galley.size().y / 2.),
        galley,
        p.text,
    );
    focus(ui, &r);
    r.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn choice<T: PartialEq>(ui: &mut Ui, value: &mut T, item: T, title: &str) {
    let p = colors(ui);
    let active = *value == item;
    let (rect, r) = ui.allocate_exact_size(
        vec2(if title.len() > 2 { 64. } else { 38. }, 30.),
        Sense::click(),
    );
    r.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), active, title)
    });
    let t = transition(ui, r.id.with("choice"), active);
    let base = if r.hovered() { p.tint } else { p.soft };
    ui.painter().rect_filled(
        rect.shrink(1.5 * (1. - t)),
        7,
        if active { p.text } else { base },
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(14.),
        if active { p.bg } else { p.text },
    );
    focus(ui, &r);
    if r.clicked() {
        *value = item;
    }
    r.on_hover_cursor(CursorIcon::PointingHand);
}
