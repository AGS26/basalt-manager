//! Window (egui) with the look of basalt.jgulfo.com: black, orange accents and a translucent background. Or in cream (`colors`).

mod app;
mod colors;
#[cfg(target_os = "linux")]
mod desktop;
mod tray;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontId, TextStyle};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use colors::*;

/// Linux: the name of its shortcut. Every window has it, so that its button in the taskbar has the icon of Magma.
pub const APP_ID: &str = "magma";

pub const ICON_256: &[u8] = include_bytes!("../../assets/magma-256.png");
/// Basalt's own icon, beside its name in the About tab.
pub const BASALT_ICON: &[u8] = include_bytes!("../../assets/basalt-256.png");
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

/// Letters of the app: those of Windows or the usual ones of Linux, the first one found, and their semibold (the first one found).
/// Without any, those of egui. The number is their size: the windows were measured with Segoe UI, and Noto and Open Sans are wider.
const LETTERS: [(&str, &[&str], f32); 7] = [
    ("segoeui.ttf", &["seguisb.ttf", "segoeuib.ttf"], 1.0),
    ("NotoSans-Regular.ttf", &["NotoSans-SemiBold.ttf", "NotoSans-Medium.ttf", "NotoSans-Bold.ttf"], 0.965),
    ("NotoSans[wght].ttf", &[], 0.965),
    ("OpenSans-Regular.ttf", &["OpenSans-SemiBold.ttf", "OpenSans-Semibold.ttf", "OpenSans-Bold.ttf"], 0.965),
    ("Ubuntu-R.ttf", &["Ubuntu-M.ttf"], 1.0),
    ("Ubuntu[wdth,wght].ttf", &[], 1.0),
    ("LiberationSans-Regular.ttf", &["LiberationSans-Bold.ttf"], 1.0),
];
/// Rows of those of Linux, over and under the line: as tall as with Segoe UI, or a scroll bar would appear in the main window.
const ROW: (f32, f32) = (1.079, 0.251);
/// Letters of the code, with their size: those of Linux are wider than Consolas.
const CODE: [(&str, f32); 7] = [
    ("CascadiaMono.ttf", 1.0),
    ("consola.ttf", 1.0),
    ("NotoSansMono-Regular.ttf", 0.92),
    ("NotoSansMono[wght].ttf", 0.92),
    ("Hack-Regular.ttf", 0.92),
    ("DejaVuSansMono.ttf", 0.92),
    ("LiberationMono-Regular.ttf", 0.92),
];

/// Their rows on Linux, as tall as those of Consolas.
const CODE_ROW: (f32, f32) = (0.93, 0.24);

/// Scripts the usual fonts do not have: (first and last characters, fonts of Windows and Linux that do, the first one found is used).
/// Those of the last ones go before the fonts of egui, that also have some, less clear. They are large, so each one is loaded when a text needs it.
const SCRIPTS: [(&[(char, char)], &[&str]); 6] = [
    // Chinese and Japanese
    (&[('\u{2e80}', '\u{312f}'), ('\u{31a0}', '\u{9fff}'), ('\u{f900}', '\u{faff}'), ('\u{ff00}', '\u{ffef}')], &["msyh.ttc", "YuGothR.ttc", "msgothic.ttc", "NotoSansCJK-Regular.ttc", "NotoSansCJKsc-Regular.otf", "wqy-microhei.ttc", "wqy-zenhei.ttc", "DroidSansFallbackFull.ttf"]),
    // Korean
    (&[('\u{1100}', '\u{11ff}'), ('\u{3130}', '\u{318f}'), ('\u{ac00}', '\u{d7af}')], &["malgun.ttf", "NotoSansCJK-Regular.ttc", "NotoSansCJKkr-Regular.otf", "NanumGothic.ttf"]),
    // arrows, mathematics and other symbols
    (&[('\u{2100}', '\u{214f}'), ('\u{2190}', '\u{2bff}'), ('\u{1d400}', '\u{1d7ff}')], &["seguisym.ttf", "DejaVuSans.ttf", "NotoSansMath-Regular.ttf", "NotoSansSymbols2-Regular.ttf"]),
    // emojis (in one colour: egui does not draw the others)
    (&[('\u{2600}', '\u{27bf}'), ('\u{1f000}', '\u{1faff}')], &["seguiemj.ttf", "NotoEmoji-Regular.ttf", "NotoEmoji[wght].ttf", "Symbola.ttf"]),
    // Thai and Lao
    (&[('\u{0e00}', '\u{0eff}')], &["LeelawUI.ttf", "tahoma.ttf", "NotoSansThai-Regular.ttf", "NotoSansThai[wdth,wght].ttf", "Loma.ttf"]),
    // Amharic and the other languages of Ethiopia
    (&[('\u{1200}', '\u{139f}'), ('\u{2d80}', '\u{2ddf}'), ('\u{ab00}', '\u{ab2f}')], &["ebrima.ttf", "NotoSansEthiopic-Regular.ttf", "NotoSansEthiopic[wdth,wght].ttf", "AbyssinicaSIL-Regular.ttf"]),
];
/// Position of the symbols in `SCRIPTS`. On Linux they are always loaded: the app has arrows, and only the letters of Windows have them.
const SIGNS: usize = 2;
/// Position of Thai in `SCRIPTS`.
const THAI: usize = 4;

/// A family with the tone marks of Thai and Lao higher than usual (see `raise_marks`). It always exists.
fn high_marks() -> FontFamily {
    FontFamily::Name("high-marks".into())
}

/// A tone mark goes over the vowel that its letter has above, and beside the long stem that some letters have. egui draws each
/// character where its font puts it, which is the place for a plain letter: behind the vowel or the stem the mark could not be
/// seen, and without it it is another word. Here those marks go to the family where they are higher, or a bit to the left.
pub(crate) fn raise_marks(mut job: egui::text::LayoutJob) -> egui::text::LayoutJob {
    /// How far to the left, for the size of the letters.
    const ASIDE: f32 = 0.13;
    if job.text.is_ascii() || !job.text.contains(|c| ('\u{0e00}'..='\u{0eff}').contains(&c)) {
        return job;
    }
    // (Lao has each character 0x80 after the one of Thai)
    let as_thai = |c: char| if ('\u{0e80}'..='\u{0eff}').contains(&c) { char::from_u32(c as u32 - 0x80).unwrap_or(c) } else { c };
    let chars: Vec<(usize, char)> = job.text.char_indices().map(|(at, c)| (at, as_thai(c))).collect();
    let is_tone = |c: char| ('\u{0e48}'..='\u{0e4c}').contains(&c);
    let is_vowel_above = |c: char| matches!(c, '\u{0e31}' | '\u{0e34}'..='\u{0e37}' | '\u{0e3b}' | '\u{0e47}' | '\u{0e4d}');
    // where each piece of text that is drawn in another way begins: (higher, to the left)
    let mut pieces: Vec<(usize, (bool, bool))> = vec![];
    let mut stem = false;
    for (i, (at, c)) in chars.iter().enumerate() {
        let above = is_tone(*c) || is_vowel_above(*c);
        let before = i.checked_sub(1).map_or(' ', |b| chars[b].1);
        // (with a vowel below or without it)
        if !above && !('\u{0e38}'..='\u{0e3a}').contains(c) {
            stem = matches!(c, 'ป' | 'ฝ' | 'ฟ');
        }
        let aside = above && stem;
        // (the "am" vowel is written after the mark, and begins with a circle over the letter)
        let high = is_tone(*c) && (is_vowel_above(before) || chars.get(i + 1).is_some_and(|n| n.1 == '\u{0e33}'));
        if pieces.last().is_none_or(|p| p.1 != (high, aside)) {
            pieces.push((*at, (high, aside)));
        }
    }
    let mut sections = vec![];
    let mut was_aside = false;
    for s in std::mem::take(&mut job.sections) {
        if s.byte_range.is_empty() {
            sections.push(s);
            continue;
        }
        let first = pieces.partition_point(|p| p.0 <= s.byte_range.start).saturating_sub(1);
        for (i, (at, (high, aside))) in pieces.iter().enumerate().skip(first).take_while(|p| p.1 .0 < s.byte_range.end) {
            let from = (*at).max(s.byte_range.start);
            let to = pieces.get(i + 1).map_or(s.byte_range.end, |n| n.0.min(s.byte_range.end));
            let mut format = s.format.clone();
            if *high {
                format.font_id.family = high_marks();
            }
            // (what comes after goes back to its place)
            let shift = (was_aside as i32 - *aside as i32) as f32 * ASIDE * format.font_id.size;
            let leading_space = if from == s.byte_range.start { s.leading_space } else { 0.0 } + shift;
            sections.push(egui::text::LayoutSection { leading_space, byte_range: from..to, format });
            was_aside = *aside;
        }
    }
    job.sections = sections;
    job
}

/// The letters of the code, a bit lower: egui puts them at the top of a row that is taller, and its cursor takes all of it.
pub(crate) fn low_code() -> FontFamily {
    FontFamily::Name("code-low".into())
}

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
    let scripts = if cfg!(windows) { scripts } else { scripts | 1 << SIGNS };
    let load = |name: &str| crate::platform::map_file(&crate::platform::font_file(name)?);
    let with_row = |name: &str, row| crate::platform::map_font(&crate::platform::font_file(name)?, row);
    let sized = |bytes, scale| Arc::new(FontData::from_static(bytes).tweak(egui::FontTweak { scale, ..Default::default() }));
    let letters = LETTERS.iter().find_map(|(name, semibold, size)| Some((with_row(name, ROW)?, *semibold, *size)));
    if let Some((b, _, size)) = letters {
        fonts
            .font_data
            .insert("ui".into(), sized(b, size));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "ui".into());
    }
    if let Some((b, size)) = letters.and_then(|l| Some((l.1.iter().find_map(|n| with_row(n, ROW))?, l.2))) {
        fonts
            .font_data
            .insert("ui-semibold".into(), sized(b, size));
    }
    if let Some((b, size)) = CODE.iter().find_map(|(name, size)| Some((with_row(name, CODE_ROW)?, *size))) {
        fonts
            .font_data
            .insert("mono".into(), sized(b, size));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "mono".into());
    }
    for (i, (_, files)) in SCRIPTS.iter().enumerate().filter(|(i, _)| scripts & (1 << i) != 0) {
        let Some((name, bytes)) = files.iter().find_map(|f| Some((*f, load(f)?))) else { continue };
        let mut font = FontData::from_static(bytes);
        if name == "NotoSansCJK-Regular.ttc" {
            font.index = 2; // it has five fonts, with the shapes of each country: those of China, as on Windows
        }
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
    // the same fonts of the rest of the text, so that the lines are equal, with that one a bit up
    let mut high = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if let Some((name, thai)) = SCRIPTS[THAI].1.iter().find_map(|n| Some((n.to_string(), fonts.font_data.get(*n)?.clone()))) {
        let up = format!("{name}-high");
        let font = FontData { tweak: egui::FontTweak { y_offset_factor: -0.2, ..Default::default() }, ..(*thai).clone() };
        fonts.font_data.insert(up.clone(), Arc::new(font));
        high.iter_mut().filter(|n| **n == name).for_each(|n| *n = up.clone());
    }
    fonts.families.insert(high_marks(), high);
    // the letters of the code in the middle of their row, for the field where it is written (on Linux they already are)
    let down = if cfg!(windows) { 0.16 } else { 0.0 };
    let low = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default().into_iter().filter_map(|name| {
        let font = fonts.font_data.get(&name)?;
        let tweak = egui::FontTweak { y_offset_factor: font.tweak.y_offset_factor + down, ..font.tweak };
        let low = FontData { tweak, ..(**font).clone() };
        fonts.font_data.insert(format!("{name}-low"), Arc::new(low));
        Some(format!("{name}-low"))
    });
    let low = low.collect();
    fonts.families.insert(low_code(), low);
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

/// Sizes of the main window: without the launch settings, and with them.
const SIMPLE: [f32; 2] = [400.0, 640.0];
pub(crate) const DETAILED: [f32; 2] = [1000.0, 600.0];

/// Without the memory there is less to show.
pub(crate) fn simple_size(memory: bool) -> [f32; 2] {
    if memory { SIMPLE } else { [SIMPLE[0], 438.0] }
}

/// Least time between two drawings of a window when the screen does not set the pace: a little less than that of one of 144 Hz.
const PACE: Duration = Duration::from_micros(6500);

/// At the beginning of each drawing of a window. Without it, what moves would be drawn thousands of times per second where
/// nobody waits for the screen (see `platform::waits_for_screen`).
pub(crate) fn pace(ctx: &egui::Context) {
    if crate::platform::waits_for_screen() {
        return;
    }
    let id = egui::Id::new(("pace", ctx.viewport_id()));
    if let Some(last) = ctx.data(|d| d.get_temp::<Instant>(id)) {
        std::thread::sleep(PACE.saturating_sub(last.elapsed()));
    }
    ctx.data_mut(|d| d.insert_temp(id, Instant::now()));
}

/// Puts a text on the clipboard. On Linux egui does it, as in its own fields: no other program is needed.
pub(crate) fn copy(ctx: &egui::Context, text: &str) {
    #[cfg(windows)]
    {
        let _ = ctx;
        crate::platform::copy_text(text);
    }
    #[cfg(not(windows))]
    ctx.copy_text(text.into());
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
        .unwrap_or_else(|| {
            // (the settings always need the wide one)
            let settings = std::env::args().any(|a| a == "--settings");
            let cfg = crate::config::load(&crate::config::config_path()).ok().filter(|c| c.ui.simple && !settings);
            cfg.map_or(DETAILED, |c| simple_size(c.ui.show_memory))
        });
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(crate::platform::WINDOW_TITLE)
        .with_app_id(APP_ID)
        .with_inner_size(size)
        .with_min_inner_size([380.0, 420.0])
        .with_transparent(true)
        // no Windows frame: the app header acts as the title bar (drag, buttons, double click)
        .with_decorations(false)
        .with_resizable(true);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    #[cfg(target_os = "linux")]
    let mut waited = None;
    #[cfg(target_os = "linux")]
    if snapshot.is_none() && std::env::args().any(|a| a == crate::platform::TO_TRAY) && crate::platform::wayland::is_plasma() {
        // (with nothing installed yet, or something wrong in the settings, the window says it)
        let path = crate::config::config_path();
        if let Some(cfg) = crate::config::load(&path).ok().filter(|_| path.exists()) {
            let lang = crate::i18n::Lang::from_pref(&cfg.ui.language);
            waited = desktop::wait_in_tray(cfg, lang);
            if waited.is_none() {
                return;
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let waited = None;
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        vsync: crate::platform::waits_for_screen(),
        ..Default::default()
    };
    let _ = eframe::run_native(
        crate::platform::WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            load_fonts(&cc.egui_ctx, 0);
            Ok(Box::new(app::BasaltApp::new(cc, snapshot, waited)))
        }),
    );
}

pub(crate) use apply_theme as theme;

#[cfg(test)]
mod tests {
    use super::*;

    /// Without any other program: whoever copies only asks egui for it.
    #[cfg(not(windows))]
    #[test]
    fn copying_a_text() {
        let ctx = egui::Context::default();
        let out = ctx.run(Default::default(), |ctx| copy(ctx, "ñ\n日本"));
        assert!(matches!(&out.platform_output.commands[..], [egui::OutputCommand::CopyText(t)] if t == "ñ\n日本"));
    }

    #[test]
    fn fonts_only_when_needed() {
        assert_eq!(scripts("ñandú — “Straße” 3 €"), 0);
        assert_eq!(scripts("hola こんにちは"), 1);
        assert_eq!(scripts("你好"), 1);
        assert_eq!(scripts("안녕"), 2);
        assert_eq!(scripts("x ∈ ℝ → 日"), 5);
        assert_eq!(scripts("😀"), 8);
        assert_eq!((scripts("ฟ้า"), scripts("ລາວ"), scripts("ሰማይ")), (16, 16, 32));
    }

    #[test]
    fn tone_marks_over_a_vowel() {
        use egui::text::{LayoutJob, TextFormat};
        let raised = |text: &str| -> Vec<String> {
            let mut job = LayoutJob::default();
            job.append("a", 3.0, TextFormat::default());
            job.append(text, 5.0, TextFormat::default());
            let job = raise_marks(job);
            // all of the text is still there, once and in order
            let mut end = 0;
            for s in &job.sections {
                assert_eq!(s.byte_range.start, end);
                end = s.byte_range.end;
            }
            assert_eq!((end, job.sections[0].leading_space, job.sections[1].leading_space), (job.text.len(), 3.0, 5.0));
            job.sections.iter().filter(|s| s.format.font_id.family == high_marks()).map(|s| job.text[s.byte_range.clone()].into()).collect()
        };
        assert_eq!(raised("ที่นี่"), ["\u{e48}", "\u{e48}"]);
        assert_eq!(raised("น้ำ"), ["\u{e49}"], "the circle of the vowel is under it");
        assert!(raised("ไม่ ผู้ ป่า ก็").is_empty(), "alone over the letter, or with the vowel below");
        // beside the stem, and the next letter in its place
        let aside = |text: &str| -> Vec<(String, f32)> {
            let job = raise_marks(LayoutJob::simple_singleline(text.into(), FontId::proportional(100.0), egui::Color32::WHITE));
            job.sections.iter().filter(|s| s.leading_space != 0.0).map(|s| (job.text[s.byte_range.clone()].into(), s.leading_space)).collect()
        };
        assert_eq!(aside("ป่า"), [("\u{e48}".to_string(), -13.0), ("า".into(), 13.0)]);
        assert_eq!(aside("ปี่ก"), [("\u{e35}".to_string(), -13.0), ("ก".into(), 13.0)], "the vowel and the mark over it go together");
        assert_eq!(aside("ปุ๋ย"), [("\u{e4b}".to_string(), -13.0), ("ย".into(), 13.0)], "with another vowel below");
        assert!(aside("ก่า").is_empty() && aside("ปก่า").is_empty());
        assert_eq!(raised("ທີ່"), ["\u{ec8}"], "Lao too");
        assert!(raised("hola ñ").is_empty() && raised("日本").is_empty());
        // drawn, the family is always there and the line is as tall as the others
        let ctx = egui::Context::default();
        fonts_for(&ctx, "ที่");
        load_fonts(&ctx, 1 << THAI);
        let mut heights = vec![];
        let _ = ctx.run(Default::default(), |ctx| {
            heights = ["ทา", "ที่"].map(|t| ctx.fonts(|f| f.layout_job(raise_marks(LayoutJob::simple_singleline(t.into(), FontId::proportional(14.0), egui::Color32::WHITE)))).size().y).to_vec();
        });
        assert_eq!(heights[0], heights[1]);
    }
}
