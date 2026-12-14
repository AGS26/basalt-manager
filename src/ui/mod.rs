//! Window (egui) with the look of basalt.jgulfo.com: black, orange accents and a translucent background. Or in cream (`colors`).

mod app;
mod colors;
#[cfg(windows)]
mod tray;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontId, TextStyle};
use std::sync::Arc;

pub use colors::*;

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

/// Scripts the usual fonts do not have: (first and last characters, fonts of Windows that do, the first one found is used).
/// Those of the last ones go before the fonts of egui, that also have some, less clear. They are large, so each one is loaded when a text needs it.
const SCRIPTS: [(&[(char, char)], &[&str]); 4] = [
    // Chinese and Japanese
    (&[('\u{2e80}', '\u{312f}'), ('\u{31a0}', '\u{9fff}'), ('\u{f900}', '\u{faff}'), ('\u{ff00}', '\u{ffef}')], &["msyh.ttc", "YuGothR.ttc", "msgothic.ttc"]),
    // Korean
    (&[('\u{1100}', '\u{11ff}'), ('\u{3130}', '\u{318f}'), ('\u{ac00}', '\u{d7af}')], &["malgun.ttf"]),
    // arrows, mathematics and other symbols
    (&[('\u{2100}', '\u{214f}'), ('\u{2190}', '\u{2bff}'), ('\u{1d400}', '\u{1d7ff}')], &["seguisym.ttf"]),
    // emojis (in one colour: egui does not draw the others)
    (&[('\u{2600}', '\u{27bf}'), ('\u{1f000}', '\u{1faff}')], &["seguiemj.ttf"]),
];

/// Bit `i`: the text needs `SCRIPTS[i]`.
fn scripts(text: &str) -> u8 {
    if text.is_ascii() {
        return 0;
    }
    let has = |ranges: &[(char, char)]| text.chars().any(|c| ranges.iter().any(|r| (r.0..=r.1).contains(&c)));
    SCRIPTS.iter().enumerate().map(|(i, s)| (has(s.0) as u8) << i).sum()
}

/// Loads the fonts a text needs, if they are not there yet.
pub(crate) fn fonts_for(ctx: &egui::Context, text: &str) {
    use std::sync::atomic::{AtomicU8, Ordering};
    static LOADED: AtomicU8 = AtomicU8::new(0);
    let needed = scripts(text);
    let loaded = LOADED.fetch_or(needed, Ordering::SeqCst);
    if needed & !loaded != 0 {
        load_fonts(ctx, loaded | needed);
    }
}

/// `scripts`: those wanted besides the usual ones (see `SCRIPTS`).
fn load_fonts(ctx: &egui::Context, scripts: u8) {
    let mut fonts = FontDefinitions::default();
    let dir = if cfg!(windows) {
        std::env::var("WINDIR")
            .map(|w| std::path::PathBuf::from(w).join("Fonts"))
            .unwrap_or_default()
    } else {
        std::path::PathBuf::new()
    };
    let try_load = |names: &[&str]| names.iter().find_map(|n| crate::platform::map_file(&dir.join(n)));
    if let Some(b) = try_load(&["segoeui.ttf"]) {
        fonts
            .font_data
            .insert("ui".into(), Arc::new(FontData::from_static(b)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "ui".into());
    }
    if let Some(b) = try_load(&["seguisb.ttf", "segoeuib.ttf"]) {
        fonts
            .font_data
            .insert("ui-semibold".into(), Arc::new(FontData::from_static(b)));
    }
    if let Some(b) = try_load(&["CascadiaMono.ttf", "consola.ttf"]) {
        fonts
            .font_data
            .insert("mono".into(), Arc::new(FontData::from_static(b)));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "mono".into());
    }
    for (i, (_, files)) in SCRIPTS.iter().enumerate().filter(|(i, _)| scripts & (1 << i) != 0) {
        let Some((name, bytes)) = files.iter().find_map(|f| Some((*f, crate::platform::map_file(&dir.join(f))?))) else { continue };
        let mut font = FontData::from_static(bytes);
        if i == 3 {
            // the emojis are larger than the letters
            font = font.tweak(egui::FontTweak { scale: 0.88, y_offset_factor: 0.08, ..Default::default() });
        }
        fonts.font_data.insert(name.into(), Arc::new(font));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let list = fonts.families.entry(family).or_default();
            let at = if i >= 2 { list.len().min(1) } else { list.len() };
            list.insert(at, name.into());
        }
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
    let light = is_light();
    ctx.set_theme(if light { egui::Theme::Light } else { egui::Theme::Dark });
    let mut v = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
    // (what is behind would only make the cream look dirty)
    v.panel_fill = if translucent { alpha(bg(), if light { 250 } else { 222 }) } else { bg() };
    v.window_fill = panel();
    v.window_stroke = egui::Stroke::new(1.0f32, alpha(orange(), 70));
    v.extreme_bg_color = field();
    v.faint_bg_color = panel();
    v.override_text_color = None;
    v.hyperlink_color = orange();
    // a still cursor: blinking draws the whole window twice a second
    v.text_cursor.blink = false;
    v.text_cursor.stroke = egui::Stroke::new(2.0f32, orange());
    v.selection.bg_fill = alpha(orange(), 90);
    v.selection.stroke = egui::Stroke::new(1.0f32, orange());
    let w = &mut v.widgets;
    if light {
        w.noninteractive.weak_bg_fill = bg(); // what is disabled fades to this
    }
    w.noninteractive.bg_stroke = egui::Stroke::new(1.0f32, rule());
    w.noninteractive.fg_stroke = egui::Stroke::new(1.0f32, fg2());
    w.inactive.bg_fill = raised();
    w.inactive.weak_bg_fill = alpha(raised(), 160);
    w.inactive.bg_stroke = egui::Stroke::new(1.0f32, rule());
    w.inactive.fg_stroke = egui::Stroke::new(1.0f32, fg());
    w.hovered.bg_fill = raised_hover();
    w.hovered.weak_bg_fill = raised_hover();
    w.hovered.bg_stroke = egui::Stroke::new(1.0f32, alpha(orange(), 115));
    w.hovered.fg_stroke = egui::Stroke::new(1.0f32, fg());
    w.active.bg_fill = alpha(orange(), 60);
    w.active.weak_bg_fill = alpha(orange(), 60);
    w.active.bg_stroke = egui::Stroke::new(1.0f32, orange());
    w.active.fg_stroke = egui::Stroke::new(1.0f32, fg());
    w.open.bg_fill = raised();
    w.open.weak_bg_fill = raised();
    w.open.bg_stroke = egui::Stroke::new(1.0f32, alpha(orange(), 115));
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
            load_fonts(&cc.egui_ctx, 0);
            Ok(Box::new(app::BasaltApp::new(cc, snapshot)))
        }),
    );
}

pub(crate) use apply_theme as theme;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_only_when_needed() {
        assert_eq!(scripts("ñandú — “Straße” 3 €"), 0);
        assert_eq!(scripts("hola こんにちは"), 1);
        assert_eq!(scripts("你好"), 1);
        assert_eq!(scripts("안녕"), 2);
        assert_eq!(scripts("x ∈ ℝ → 日"), 5);
        assert_eq!(scripts("😀"), 8);
    }
}
