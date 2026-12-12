//! Window (egui) with the look of basalt.jgulfo.com: black, orange accents and a translucent background.

mod app;
#[cfg(windows)]
mod tray;

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, TextStyle};
use std::sync::Arc;

// Palette (CSS variables of basalt.jgulfo.com)
pub const BG: Color32 = Color32::from_rgb(0x0e, 0x11, 0x14);
pub const PANEL: Color32 = Color32::from_rgb(0x15, 0x1a, 0x1f);
pub const RAISED: Color32 = Color32::from_rgb(0x2a, 0x33, 0x3c);
pub const LINE: Color32 = Color32::from_rgb(0x28, 0x31, 0x3a);
pub const FG: Color32 = Color32::from_rgb(0xe9, 0xec, 0xee);
pub const FG2: Color32 = Color32::from_rgb(0x9a, 0xa4, 0xad);
pub const FG3: Color32 = Color32::from_rgb(0x6f, 0x79, 0x82);
pub const ACCENT: Color32 = Color32::from_rgb(0xff, 0x7a, 0x3d);
pub const ON_ACCENT: Color32 = BG;
pub const ERROR: Color32 = Color32::from_rgb(0xff, 0x5d, 0x5d);

pub const ICON_256: &[u8] = include_bytes!("../../assets/magma-256.png");
/// Basalt's own icon, beside its name in the About tab.
pub const BASALT_ICON: &[u8] = include_bytes!("../../assets/basalt-256.png");
#[cfg_attr(not(windows), allow(dead_code))]
pub const ICON_32: &[u8] = include_bytes!("../../assets/magma-32.png");

/// PNG -> (rgba, width, height)
pub fn decode_png(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut dec = png::Decoder::new(bytes);
    dec.set_transformations(png::Transformations::EXPAND);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .chunks(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        _ => return None,
    };
    Some((rgba, info.width, info.height))
}

pub fn alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn load_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let dir = if cfg!(windows) {
        std::env::var("WINDIR")
            .map(|w| std::path::PathBuf::from(w).join("Fonts"))
            .unwrap_or_default()
    } else {
        std::path::PathBuf::new()
    };
    let try_load = |names: &[&str]| names.iter().find_map(|n| std::fs::read(dir.join(n)).ok());
    if let Some(b) = try_load(&["segoeui.ttf"]) {
        fonts
            .font_data
            .insert("ui".into(), Arc::new(FontData::from_owned(b)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "ui".into());
    }
    if let Some(b) = try_load(&["seguisb.ttf", "segoeuib.ttf"]) {
        fonts
            .font_data
            .insert("ui-semibold".into(), Arc::new(FontData::from_owned(b)));
    }
    if let Some(b) = try_load(&["CascadiaMono.ttf", "consola.ttf"]) {
        fonts
            .font_data
            .insert("mono".into(), Arc::new(FontData::from_owned(b)));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "mono".into());
    }
    let mut semi: Vec<String> = vec![];
    if fonts.font_data.contains_key("ui-semibold") {
        semi.push("ui-semibold".into());
    }
    semi.extend(
        fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default(),
    );
    fonts
        .families
        .insert(FontFamily::Name("semibold".into()), semi);
    ctx.set_fonts(fonts);
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub(crate) fn apply_theme(ctx: &egui::Context, translucent: bool) {
    ctx.set_theme(egui::Theme::Dark);
    let mut v = egui::Visuals::dark();
    v.panel_fill = if translucent { alpha(BG, 222) } else { BG };
    v.window_fill = PANEL;
    v.window_stroke = egui::Stroke::new(1.0f32, alpha(ACCENT, 70));
    v.extreme_bg_color = Color32::from_rgb(0x0a, 0x0c, 0x0f);
    v.faint_bg_color = PANEL;
    v.override_text_color = None;
    v.hyperlink_color = ACCENT;
    v.selection.bg_fill = alpha(ACCENT, 90);
    v.selection.stroke = egui::Stroke::new(1.0f32, ACCENT);
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = egui::Stroke::new(1.0f32, LINE);
    w.noninteractive.fg_stroke = egui::Stroke::new(1.0f32, FG2);
    w.inactive.bg_fill = RAISED;
    w.inactive.weak_bg_fill = alpha(RAISED, 160);
    w.inactive.bg_stroke = egui::Stroke::new(1.0f32, LINE);
    w.inactive.fg_stroke = egui::Stroke::new(1.0f32, FG);
    w.hovered.bg_fill = Color32::from_rgb(0x33, 0x3d, 0x47);
    w.hovered.weak_bg_fill = Color32::from_rgb(0x33, 0x3d, 0x47);
    w.hovered.bg_stroke = egui::Stroke::new(1.0f32, alpha(ACCENT, 115));
    w.hovered.fg_stroke = egui::Stroke::new(1.0f32, FG);
    w.active.bg_fill = alpha(ACCENT, 60);
    w.active.weak_bg_fill = alpha(ACCENT, 60);
    w.active.bg_stroke = egui::Stroke::new(1.0f32, ACCENT);
    w.active.fg_stroke = egui::Stroke::new(1.0f32, FG);
    w.open.bg_fill = RAISED;
    w.open.weak_bg_fill = RAISED;
    w.open.bg_stroke = egui::Stroke::new(1.0f32, alpha(ACCENT, 115));
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.0));
        s.text_styles
            .insert(TextStyle::Button, FontId::proportional(14.0));
        s.text_styles
            .insert(TextStyle::Small, FontId::proportional(12.0));
        s.text_styles
            .insert(TextStyle::Monospace, FontId::monospace(13.0));
        s.text_styles.insert(TextStyle::Heading, semibold(20.0));
        s.spacing.item_spacing = egui::vec2(8.0, 7.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.interact_size.y = 26.0;
    });
}

pub fn run(snapshot: Option<std::path::PathBuf>) {
    let icon = decode_png(ICON_256).map(|(rgba, w, h)| egui::IconData {
        rgba,
        width: w,
        height: h,
    });
    // --size WIDTHxHEIGHT: initial size (useful to review the layout with --snapshot)
    let size = std::env::args()
        .skip_while(|a| a != "--size")
        .nth(1)
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?])
        })
        .unwrap_or([1000.0, 580.0]);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(crate::platform::WINDOW_TITLE)
        .with_inner_size(size)
        .with_min_inner_size([380.0, 420.0])
        .with_transparent(true)
        // no Windows frame: the app header acts as the title bar (drag, buttons, double click)
        .with_decorations(false)
        .with_resizable(true);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    let _ = eframe::run_native(
        crate::platform::WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            load_fonts(&cc.egui_ctx);
            Ok(Box::new(app::BasaltApp::new(cc, snapshot)))
        }),
    );
}

pub(crate) use apply_theme as theme;
