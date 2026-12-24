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
        [246, 255, 235, 219, 92, 18, 223]
    } else {
        [14, 23, 37, 55, 179, 246, 53]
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
    v.panel_fill = p.bg;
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
        s.animation_time = 0.;
        s.spacing.item_spacing = vec2(8., 8.);
        s.spacing.interact_size.y = 26.;
        s.spacing.button_padding = vec2(10., 6.);
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(14.));
    });
}
