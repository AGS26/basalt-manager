//! Linux with Wayland: what egui does not get from winit there (see `platform::wayland`). At the beginning of each drawing of
//! a window, what was dropped or pasted is put with the rest of its input, as if it had come with it. And the way for other
//! threads (the tray, another instance) to reach the window.

use super::app::chat_window;
use super::tray;
use crate::config::Config;
use crate::controller::{Cmd, Controller, Phase};
use crate::i18n::Lang;
use crate::{attach, platform};
use eframe::egui::{self, Event, Key};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The chat takes files and images now: not while a file is being changed in it.
static TAKES_FILES: AtomicBool = AtomicBool::new(false);
/// Pasted files, for the chat.
static FILES: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);
/// Texts that egui did not paste, and their window.
static TEXTS: Mutex<Vec<(egui::ViewportId, String)>> = Mutex::new(vec![]);

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The window, for those who need it to look at what they have left for it.
static WINDOW: Mutex<Option<egui::Context>> = Mutex::new(None);

/// The same for `wait_in_tray`, while there is no window.
static WAITING: Mutex<Option<Sender<()>>> = Mutex::new(None);

/// Opened with the session: there is only the icon of the tray, without a window (nor anything of the graphics card) until the
/// first time that it is needed. None: it was closed there.
pub fn wait_in_tray(cfg: Config, lang: Lang) -> Option<Controller> {
    let (tx, rx) = std::sync::mpsc::channel();
    *locked(&WAITING) = Some(tx);
    let ctrl = Controller::new(cfg, lang, std::sync::Arc::new(wake));
    platform::hide_window(0);
    platform::when_asked_to_show(wake);
    tray::set_lang(lang);
    tray::create(ctrl.clone());
    let mut loading = false;
    let mut baseline_pending = true;
    while rx.recv().is_ok() {
        while rx.try_recv().is_ok() {}
        tray::refresh(&ctrl);
        let snap = ctrl.snapshot();
        // A whole session can pass without creating BasaltApp. Migrate only the settings we loaded.
        if baseline_pending && snap.probe.as_ref().is_some_and(|p| p.version.is_some()) && !snap.probing {
            let mut cfg = ctrl.config();
            if let Some(release) = snap.probed_release(&cfg) {
                baseline_pending = false;
                let path = crate::config::config_path();
                if crate::config::load(&path).as_ref() == Ok(&cfg) && cfg.baseline_tests(&release)
                    && crate::config::save(&path, &cfg).is_ok()
                {
                    ctrl.send(Cmd::SetConfig(cfg));
                }
            }
        }
        if std::mem::replace(&mut loading, snap.phase == Phase::Starting) && snap.can_chat() && ctrl.config().ui.chat_at_start {
            tray::CHAT_REQUESTED.store(true, Ordering::SeqCst);
        }
        if tray::QUIT_REQUESTED.load(Ordering::SeqCst) && !snap.phase.active() {
            tray::remove();
            return None;
        }
        // (the window goes on with them)
        if platform::asked_to_show(0) {
            platform::show_window(0);
            break;
        }
        if tray::START_REQUESTED.load(Ordering::SeqCst) {
            let cfg = ctrl.config();
            if !snap.probe_pending(&cfg) {
                if !snap.phase.active() && !snap.foreign() && snap.problems.is_empty() && snap.offers_test(&cfg, &cfg.model) {
                    break;
                }
                if tray::START_REQUESTED.swap(false, Ordering::SeqCst) && !snap.phase.active() && !snap.foreign() {
                    ctrl.send(Cmd::Start);
                }
            }
        }
        if [&tray::QUIT_REQUESTED, &tray::CHAT_REQUESTED].iter().any(|r| r.load(Ordering::SeqCst)) {
            break;
        }
    }
    *locked(&WAITING) = None;
    Some(ctrl)
}

/// What has been asked for from another thread is seen now.
pub fn wake() {
    if let Some(waiting) = &*locked(&WAITING) {
        let _ = waiting.send(());
        return;
    }
    let window = locked(&WINDOW).clone();
    if let Some(ctx) = window {
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }
}

/// Once, with the main window just made. True: it can be put in front and hidden with the functions of `platform`.
pub fn begin(cc: &eframe::CreationContext<'_>) -> bool {
    *locked(&WINDOW) = Some(cc.egui_ctx.clone());
    let there = reach(cc);
    // (another instance can ask for the window before it is made, but not see it)
    let ctx = cc.egui_ctx.clone();
    platform::when_asked_to_show(move || {
        if !there {
            // X11; a Wayland without this can only ask for attention
            use egui::{UserAttentionType, ViewportCommand as Do, ViewportId};
            for c in [Do::Minimized(false), Do::Focus, Do::RequestUserAttention(UserAttentionType::Informational)] {
                ctx.send_viewport_cmd_to(ViewportId::ROOT, c);
            }
        }
        wake();
    });
    there
}

fn reach(cc: &eframe::CreationContext<'_>) -> bool {
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    let handles = (cc.display_handle().map(|h| h.as_raw()), cc.window_handle().map(|h| h.as_raw()));
    let (Ok(RawDisplayHandle::Wayland(display)), Ok(RawWindowHandle::Wayland(window))) = handles else { return false };
    let ctx = cc.egui_ctx.clone();
    let changed = move || [chat_window::id(), egui::ViewportId::ROOT].into_iter().for_each(|w| ctx.request_repaint_of(w));
    // (`BasaltApp::on_exit` stops it, before winit ends)
    if unsafe { platform::wayland::start(display.display.as_ptr(), window.surface.as_ptr(), changed) } {
        cc.egui_ctx.on_begin_pass("desktop", std::sync::Arc::new(before));
    }
    platform::wayland::can_raise()
}

pub fn takes_files(yes: bool) {
    TAKES_FILES.store(yes, Ordering::Relaxed);
}

fn before(ctx: &egui::Context) {
    let window = ctx.viewport_id();
    let chat = window == chat_window::id();
    let focused = ctx.input(|i| i.raw.focused);
    if focused {
        platform::wayland::focused(chat);
    }
    if chat {
        let (over, mut dropped) = platform::wayland::dragged();
        dropped.append(&mut locked(&FILES));
        ctx.input_mut(|i| {
            i.raw.hovered_files.extend(over.into_iter().map(|path| egui::HoveredFile { path: Some(path), ..Default::default() }));
            i.raw.dropped_files.extend(dropped.into_iter().map(|path| egui::DroppedFile { path: Some(path), ..Default::default() }));
        });
    }
    let here: Vec<String> = {
        let mut texts = locked(&TEXTS);
        let (mine, rest) = std::mem::take(&mut *texts).into_iter().partition(|t| t.0 == window);
        *texts = rest;
        let mine: Vec<_> = mine;
        mine.into_iter().map(|t| t.1).collect()
    };
    let files = chat && TAKES_FILES.load(Ordering::Relaxed) && (platform::clipboard_has_files() || platform::clipboard_has_image());
    let id = egui::Id::new(("pasting", window));
    let mut keys = ctx.data(|d| d.get_temp::<Keys>(id)).unwrap_or_default();
    let asked = ctx.input_mut(|i| {
        let command = i.modifiers.command;
        let asked = keys.follow(&mut i.events, command, files, Instant::now());
        i.events.extend(here.into_iter().map(Event::Paste));
        asked
    });
    ctx.data_mut(|d| d.insert_temp(id, keys));
    match asked {
        Some(Asked::Files(text)) => paste(ctx, text),
        Some(Asked::Text) if platform::wayland::clipboard_has_text() => {
            let ctx = ctx.clone();
            let read = move || {
                if let Some(text) = platform::wayland::clipboard_text() {
                    give_text(&ctx, window, text);
                }
            };
            let _ = std::thread::Builder::new().name("paste".into()).spawn(read);
        }
        _ => {}
    }
}

fn give_text(ctx: &egui::Context, window: egui::ViewportId, text: String) {
    locked(&TEXTS).push((window, text));
    ctx.request_repaint_of(window);
}

/// The files or the image of the clipboard, to the chat, or that text if there is none. In a thread: the program that has
/// them gives them when it can.
pub fn paste(ctx: &egui::Context, text: Option<String>) {
    let ctx = ctx.clone();
    let read = move || {
        let mut files = platform::clipboard_files();
        if files.is_empty() {
            files.extend(platform::clipboard_image().and_then(|png| attach::keep_pasted(&png)));
        }
        if !files.is_empty() {
            locked(&FILES).extend(files);
            ctx.request_repaint_of(chat_window::id());
        } else if let Some(text) = text.or_else(platform::wayland::clipboard_text) {
            give_text(&ctx, chat_window::id(), text);
        }
    };
    let _ = std::thread::Builder::new().name("paste".into()).spawn(read);
}

#[derive(PartialEq, Debug)]
enum Asked {
    /// With the text that egui was going to paste.
    Files(Option<String>),
    /// egui has not pasted any.
    Text,
}

/// The keys of a window that have to do with pasting. egui keeps Ctrl+V for itself and only gives the text, if there is one;
/// what does arrive is that the key is released, without having been pressed.
#[derive(Clone, Default)]
struct Keys {
    /// V was pressed alone: it was a letter.
    letter: bool,
    /// When Ctrl was last seen. (It can be released before the V; and with another key, the desktop has shortcuts with V)
    command: Option<Instant>,
    pasted: bool,
    /// Text that was taken from egui, for there are files too.
    text: Option<String>,
}

impl Keys {
    /// `files`: there are files or an image, and here they can be pasted.
    fn follow(&mut self, events: &mut Vec<Event>, command: bool, files: bool, now: Instant) -> Option<Asked> {
        if command {
            self.command = Some(now);
        }
        let mut asked = None;
        events.retain_mut(|e| match e {
            Event::Paste(text) => {
                self.pasted = true;
                if files {
                    self.text = Some(std::mem::take(text));
                }
                !files
            }
            Event::Key { key: key @ (Key::V | Key::Paste), pressed, modifiers, .. } => {
                if *pressed {
                    self.letter = true;
                    return true;
                }
                let command = *key == Key::Paste || modifiers.command || self.command.is_some_and(|at| now - at < Duration::from_secs(1));
                let (letter, pasted, text) = (std::mem::take(&mut self.letter), std::mem::take(&mut self.pasted), self.text.take());
                if command && !letter {
                    asked = match () {
                        _ if files => Some(Asked::Files(text)),
                        _ if !pasted => Some(Asked::Text),
                        _ => asked.take(),
                    };
                }
                true
            }
            _ => true,
        });
        asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Modifiers;

    fn v(pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key { key: Key::V, physical_key: None, pressed, repeat: false, modifiers }
    }

    /// Each step: the events of a drawing, whether Ctrl is down, whether there are files. Returns what was asked for in each
    /// one, and what is left for egui.
    fn run(steps: Vec<(Vec<Event>, bool, bool)>) -> (Vec<Option<Asked>>, Vec<Event>) {
        let (mut keys, mut left) = (Keys::default(), vec![]);
        let mut now = Instant::now();
        let each = |(mut events, command, files): (Vec<Event>, bool, bool)| {
            now += Duration::from_millis(50);
            let asked = keys.follow(&mut events, command, files, now);
            left.extend(events);
            asked
        };
        (steps.into_iter().map(each).collect(), left)
    }

    #[test]
    fn pasting_files() {
        // nothing arrives until V is released; also if Ctrl was released before
        for (held, at_release) in [(Modifiers::COMMAND, true), (Modifiers::NONE, false)] {
            let (asked, _) = run(vec![(vec![], true, true), (vec![v(false, held)], at_release, true)]);
            assert_eq!(asked, [None, Some(Asked::Files(None))]);
        }
        // the paths that some programs also give as a text are not written
        let (asked, left) = run(vec![(vec![Event::Paste("/a".into())], true, true), (vec![v(false, Modifiers::COMMAND)], true, true)]);
        assert_eq!(asked, [None, Some(Asked::Files(Some("/a".into())))]);
        assert_eq!(left.len(), 1);
    }

    #[test]
    fn a_text_is_pasted_once() {
        let paste = || Event::Paste("a".into());
        let up = || v(false, Modifiers::COMMAND);
        let (asked, left) = run(vec![(vec![paste()], true, false), (vec![up()], true, false), (vec![paste(), up()], true, false)]);
        assert_eq!(asked, [None, None, None]);
        assert_eq!(left.len(), 4, "egui has already done it");
        // (where only one of the two is told about the clipboard)
        let (asked, _) = run(vec![(vec![], true, false), (vec![up()], true, false)]);
        assert_eq!(asked[1], Some(Asked::Text));
    }

    #[test]
    fn a_letter_is_not_pasting() {
        let none = Modifiers::NONE;
        let (asked, left) = run(vec![(vec![v(true, none), Event::Text("v".into())], false, true), (vec![v(false, none)], false, true)]);
        assert_eq!((asked, left.len()), (vec![None, None], 3));
        // pressed before this window had the keyboard, or with the key of the desktop
        assert_eq!(run(vec![(vec![v(false, none)], false, true)]).0, [None]);
        // Ctrl+V after a letter
        let letter = (vec![v(true, none), v(false, none)], false, true);
        assert_eq!(run(vec![letter, (vec![v(false, Modifiers::COMMAND)], true, true)]).0, [None, Some(Asked::Files(None))]);
    }
}
