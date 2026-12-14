//! The colours of the app: a dark set, from basalt.jgulfo.com, and a light one in cream. The one in use can change at any
//! moment, so nothing keeps a colour: it is asked for each time it is drawn.

use eframe::egui::Color32;
use std::sync::atomic::{AtomicBool, Ordering};

struct Palette {
    bg: Color32,
    panel: Color32,
    raised: Color32,
    raised_hover: Color32,
    rule: Color32,
    fg: Color32,
    fg2: Color32,
    fg3: Color32,
    on_flame: Color32,
    /// Where one writes.
    field: Color32,
    talk: Color32,
    incognito: Color32,
    /// What is beside the conversation.
    side: Color32,
    code: Color32,
    /// The part of a bar that is still empty.
    empty: Color32,
    others: Color32,
    /// Bars that are not the best one.
    plain: Color32,
    /// What covers the window behind a panel.
    shade: Color32,
    /// The columns of the header: their sides, top and edges.
    stone: [Color32; 5],
    /// From here on: the usual one, and the one for people who do not tell some colours apart.
    /// The orange for letters and thin lines, and for large areas.
    orange: [Color32; 2],
    flame: [Color32; 2],
    flame_hover: [Color32; 2],
    error: [Color32; 2],
    good: [Color32; 2],
    cyan: [Color32; 2],
    blue: [Color32; 2],
    /// Background of a line that is new.
    new_line: [Color32; 2],
    /// Background of a line that is gone.
    gone_line: [Color32; 2],
}

const fn c(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

const DARK: Palette = Palette {
    bg: c(0x0e1114),
    panel: c(0x151a1f),
    raised: c(0x2a333c),
    raised_hover: c(0x333d47),
    rule: c(0x28313a),
    fg: c(0xe9ecee),
    fg2: c(0x9aa4ad),
    fg3: c(0x6f7982),
    on_flame: c(0x0e1114),
    field: c(0x0a0c0f),
    talk: c(0x0e1114),
    incognito: c(0x16171d),
    side: c(0x0a0d10),
    code: c(0x0a0c0f),
    empty: c(0x222a31),
    others: c(0x56606a),
    plain: c(0x5d7a96),
    shade: Color32::from_black_alpha(170),
    stone: [c(0x1a2026), c(0x2a323a), c(0x20272e), c(0x4a5661), c(0x0b0e11)],
    orange: [c(0xff7a3d), c(0xf08800)],
    flame: [c(0xff7a3d), c(0xf08800)],
    flame_hover: [c(0xff8d5a), c(0xff9f2e)],
    error: [c(0xff5d5d), c(0xffd84a)],
    good: [c(0x2fae86), c(0xbfe3ff)],
    cyan: [c(0x35c3df), c(0x4aa8ff)],
    blue: [c(0x4d8fcb), c(0x2f7fd6)],
    new_line: [c(0x10343c), c(0x152d42)],
    gone_line: [c(0x402114), c(0x40290a)],
};

/// Each cream has its place: the window, darker than its cards; what is beside the conversation, darker than it.
const LIGHT: Palette = Palette {
    bg: c(0xece2d0),
    panel: c(0xfdf9f1),
    raised: c(0xdccdb3),
    raised_hover: c(0xd2c0a2),
    rule: c(0xcdbd9f),
    fg: c(0x29231b),
    fg2: c(0x5a5043),
    fg3: c(0x74695a),
    on_flame: Color32::WHITE,
    field: c(0xffffff),
    talk: c(0xf8f2e6),
    incognito: c(0xe9eff0),
    side: c(0xe6dac5),
    code: c(0xece2cf),
    empty: c(0xddcfb7),
    others: c(0xa3957f),
    plain: c(0x8fa3b5),
    shade: Color32::from_rgba_premultiplied(0x0c, 0x0a, 0x06, 76),
    stone: [c(0xc0ae8e), c(0xa8946f), c(0xb3a07d), c(0xd8c9ad), c(0xf3ebdc)],
    orange: [c(0xb8450f), c(0xa84f00)],
    flame: [c(0xdb571c), c(0xc96500)],
    flame_hover: [c(0xe86a30), c(0xdb7610)],
    error: [c(0xa0103f), c(0x560f3a)],
    good: [c(0x1b7f5e), c(0x0e4c86)],
    cyan: [c(0x08748c), c(0x1a72ba)],
    blue: [c(0x3a78b5), c(0x6fa8dc)],
    new_line: [c(0x9bd0d6), c(0xa3c6ec)],
    gone_line: [c(0xf0b391), c(0xf0bd7e)],
};

/// The light colours are in use.
static IS_LIGHT: AtomicBool = AtomicBool::new(false);
/// Set for people who do not tell red from green, or orange, apart (Settings → Application). Those of both sets were chosen
/// with a simulation of protanopia, deuteranopia and tritanopia (OKLab distances): every pair that means something different
/// is at least 12 apart. The orange is yellower: the usual one gets close to the greys without the red.
pub static COLOR_BLIND: AtomicBool = AtomicBool::new(false);

pub fn is_light() -> bool {
    IS_LIGHT.load(Ordering::Relaxed)
}

/// Returns whether they were the others.
pub fn use_light(on: bool) -> bool {
    IS_LIGHT.swap(on, Ordering::Relaxed) != on
}

fn now() -> &'static Palette {
    if is_light() {
        &LIGHT
    } else {
        &DARK
    }
}

fn for_everyone(pair: [Color32; 2]) -> Color32 {
    pair[COLOR_BLIND.load(Ordering::Relaxed) as usize]
}

macro_rules! colors {
    ($($name:ident)*) => { $(pub fn $name() -> Color32 { now().$name })* };
}
macro_rules! colors_for_everyone {
    ($($name:ident)*) => { $(pub fn $name() -> Color32 { for_everyone(now().$name) })* };
}
colors_for_everyone!(orange flame flame_hover new_line gone_line);
colors!(bg panel raised raised_hover rule fg fg2 fg3 on_flame field talk incognito side code empty others plain shade);

pub fn stone() -> [Color32; 5] {
    now().stone
}

pub fn error_color() -> Color32 {
    for_everyone(now().error)
}

/// Something is all right, or in use. The memory of the conversation too.
pub fn good() -> Color32 {
    for_everyone(now().good)
}

/// The orange of an incognito chat, and what is new in a file.
pub fn incognito_color() -> Color32 {
    for_everyone(now().cyan)
}

/// The fixed part of the memory.
pub fn mem_fixed() -> Color32 {
    for_everyone(now().blue)
}

/// `color` as a veil. egui mixes it so that over black a little of it is already seen, and over cream it would only bleach
/// it: there the same amount is mixed as paint.
pub fn alpha(color: Color32, a: u8) -> Color32 {
    if is_light() {
        color.gamma_multiply((a as f32 / 255.0).powf(0.625))
    } else {
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let x = eframe::egui::Rgba::from(c);
            0.2126 * x.r() + 0.7152 * x.g() + 0.0722 * x.b() + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn letters_can_be_read() {
        for p in [&DARK, &LIGHT] {
            for back in [p.bg, p.panel, p.talk, p.side, p.code, p.field] {
                assert!(contrast(p.fg, back) > 10.0);
                assert!(contrast(p.fg2, back) > 5.5);
                assert!(contrast(p.fg3, back) > 3.8, "{:?}", contrast(p.fg3, back));
                for orange in p.orange {
                    assert!(contrast(orange, back) > 3.8, "{:?}", contrast(orange, back));
                }
                assert!(contrast(p.error[0], back).min(contrast(p.error[1], back)) > 4.5);
            }
            assert!(p.flame.iter().all(|f| contrast(p.on_flame, *f) > 3.5));
            for line in p.new_line.into_iter().chain(p.gone_line) {
                assert!(contrast(p.fg, line) > 8.0);
                assert!(contrast(line, p.side) > 1.2, "a changed line stands out: {:?}", contrast(line, p.side));
            }
        }
    }
}
