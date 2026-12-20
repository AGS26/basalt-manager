//! What winit 0.30 does not do on Wayland: files and images from the clipboard, what is dragged over a window, putting a window
//! in front and, with Plasma, taking the main one out of the taskbar. It uses the connection of winit, with a queue and a
//! thread of its own, so it has the same windows and gets the same clipboard. Where there is no Wayland, or it offers none of
//! this, there is nothing here and the rest goes on the same.

use std::collections::HashSet;
use std::ffi::{c_void, OsString};
use std::io::Read;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_data_device, wl_data_device_manager, wl_data_offer, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_surface};
use wayland_client::{delegate_noop, event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::xdg::activation::v1::client::{xdg_activation_token_v1, xdg_activation_v1::XdgActivationV1};
use wayland_protocols_plasma::plasma_shell::client::{org_kde_plasma_shell::OrgKdePlasmaShell, org_kde_plasma_surface::OrgKdePlasmaSurface};
use wl_data_device_manager::DndAction;
use wl_data_offer::WlDataOffer;
use wl_surface::WlSurface;

const FILES: &str = "text/uri-list";
const IMAGE: &str = "image/png";
/// From the best to the worst.
const TEXTS: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];
/// The most that is read of an image, of a text and of a list of files. (Basalt takes images of up to 32 MiB)
const MOST: usize = 64 << 20;
/// The other program has this long to begin to give what was asked for, and to go on.
const PATIENCE: Duration = Duration::from_secs(5);

/// The formats of an offer, that arrive one by one before it is used.
type Formats = Mutex<Vec<String>>;

#[derive(Default)]
struct State {
    /// What was copied last, here or in another program. It is only read when it is pasted.
    clipboard: Option<WlDataOffer>,
    /// The window that has the keyboard.
    keyboard: Option<WlSurface>,
    /// The number of the last key or click, or of when the keyboard came: the desktop only lets a window be put in front because
    /// of the last one.
    serial: u32,
    /// The window of the chat, once it has had the keyboard.
    chat: Option<WlSurface>,
    /// The windows where nothing can be dropped (see `focused`).
    closed: HashSet<u32>,
    /// What is over the window that takes files.
    over: Vec<PathBuf>,
    dropped: Vec<PathBuf>,
}

struct Desktop {
    conn: Connection,
    handle: QueueHandle<Thread>,
    seat: wl_seat::WlSeat,
    main: WlSurface,
    activation: Option<XdgActivationV1>,
    /// What Plasma lets be done with the main window.
    plasma: Option<OrgKdePlasmaSurface>,
    state: Mutex<State>,
    /// Written to end the thread.
    end: OwnedFd,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

static DESKTOP: RwLock<Option<Arc<Desktop>>> = RwLock::new(None);

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// Hold the guard throughout each use of winit's borrowed display, including on paste threads.
fn desktop() -> RwLockReadGuard<'static, Option<Arc<Desktop>>> {
    DESKTOP.read().unwrap_or_else(|e| e.into_inner())
}

/// Once, with the main window just made. `changed` is called, in another thread, when there is something new here.
///
/// # Safety
/// `display` and `surface` are those of winit, and `stop` is called before they end.
pub unsafe fn start(display: *mut c_void, surface: *mut c_void, changed: impl Fn() + Send + 'static) -> bool {
    let mut place = DESKTOP.write().unwrap_or_else(|e| e.into_inner());
    if place.is_none() {
        *place = connect(display, surface, Box::new(changed));
    }
    place.is_some()
}

unsafe fn connect(display: *mut c_void, surface: *mut c_void, changed: Box<dyn Fn() + Send>) -> Option<Arc<Desktop>> {
    let conn = Connection::from_backend(Backend::from_foreign_display(display.cast()));
    let main = WlSurface::from_id(&conn, ObjectId::from_ptr(WlSurface::interface(), surface.cast()).ok()?).ok()?;
    let (globals, queue) = registry_queue_init::<Thread>(&conn).ok()?;
    let handle = queue.handle();
    let seat: wl_seat::WlSeat = globals.bind(&handle, 1..=5, ()).ok()?;
    let manager: wl_data_device_manager::WlDataDeviceManager = globals.bind(&handle, 1..=3, ()).ok()?;
    let device = manager.get_data_device(&seat, &handle, ());
    let shell = globals.bind::<OrgKdePlasmaShell, _, _>(&handle, HIDES..=8, ()).ok();
    let end = libc::eventfd(0, libc::EFD_CLOEXEC);
    if end < 0 {
        return None;
    }
    let desktop = Arc::new(Desktop {
        activation: globals.bind(&handle, 1..=1, ()).ok(),
        plasma: shell.map(|s| s.get_surface(&main, &handle, ())),
        state: Mutex::new(State { closed: HashSet::from([main.id().protocol_id()]), ..Default::default() }),
        end: OwnedFd::from_raw_fd(end),
        thread: Mutex::new(None),
        conn,
        handle,
        seat,
        main,
    });
    let thread = Thread { desktop: desktop.clone(), changed, drag: None, keyboard: None, pointer: None, _device: device };
    let run = move || listen(queue, thread);
    *locked(&desktop.thread) = Some(std::thread::Builder::new().name("wayland".into()).spawn(run).ok()?);
    Some(desktop)
}

/// Before winit closes the connection.
pub fn stop() {
    let Some(desktop) = disconnect(&DESKTOP, |d| &d.end) else { return };
    let thread = locked(&desktop.thread).take();
    let _ = thread.map(|t| t.join());
}

// Wake all pipe readers before waiting for exclusive access. Nobody consumes the event,
// so a reader that has yet to reach poll will also see it. Release the lock before joining.
fn disconnect<T>(place: &RwLock<Option<T>>, end: impl FnOnce(&T) -> &OwnedFd) -> Option<T> {
    {
        let current = place.read().unwrap_or_else(|e| e.into_inner());
        let fd = end(current.as_ref()?).as_raw_fd();
        let one = 1u64.to_ne_bytes();
        while unsafe { libc::write(fd, one.as_ptr().cast(), one.len()) } < 0 {
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                break;
            }
        }
    }
    place.write().unwrap_or_else(|e| e.into_inner()).take()
}

pub fn ready() -> bool {
    desktop().is_some()
}

/// The first version of the shell of Plasma that takes a window out of Alt+Tab.
const HIDES: u32 = 5;

/// Can the main window be hidden here? Without the window: it looks at the desktop with a connection of its own.
pub fn is_plasma() -> bool {
    struct Look;
    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Look {
        fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
    }
    let Ok(conn) = Connection::connect_to_env() else { return false };
    let Ok((globals, _queue)) = registry_queue_init::<Look>(&conn) else { return false };
    let (shell, activation) = (OrgKdePlasmaShell::interface().name, XdgActivationV1::interface().name);
    globals.contents().with_list(|l| l.iter().any(|g| g.interface == shell && g.version >= HIDES) && l.iter().any(|g| g.interface == activation))
}

/// Can a window be put in front?
pub fn can_raise() -> bool {
    desktop().as_deref().is_some_and(|d| d.activation.is_some())
}

/// Takes the button of the main window out of the taskbar, and its place in Alt+Tab, or puts them back.
pub fn out_of_taskbar(out: bool) {
    let place = desktop();
    let Some(desktop) = place.as_deref() else { return };
    if let Some(window) = &desktop.plasma {
        window.set_skip_taskbar(out as u32);
        window.set_skip_switcher(out as u32);
        let _ = desktop.conn.flush();
    }
}

/// Asks for a token to put a window in front, in the name of the one that the user is using. It arrives in a moment at
/// `super::keep_token`; if that one is of another program, it will be good for nothing but to ask for attention.
pub fn ask_for_token() {
    let place = desktop();
    let Some(desktop) = place.as_deref() else { return };
    let Some(activation) = &desktop.activation else { return };
    let token = activation.get_activation_token(&desktop.handle, ());
    let (chat, serial) = {
        let state = locked(&desktop.state);
        (state.chat.clone().filter(|c| state.keyboard.as_ref() == Some(c)), state.serial)
    };
    token.set_serial(serial, &desktop.seat);
    token.set_surface(chat.as_ref().unwrap_or(&desktop.main));
    token.commit();
    let _ = desktop.conn.flush();
}

/// Puts the main window or the one of the chat in front, also if it is minimized.
pub fn raise(chat: bool, token: String) {
    let place = desktop();
    let Some(desktop) = place.as_deref() else { return };
    let window = if chat { locked(&desktop.state).chat.clone() } else { Some(desktop.main.clone()) };
    if let (Some(activation), Some(window)) = (&desktop.activation, window) {
        activation.activate(token, &window);
        let _ = desktop.conn.flush();
    }
}

/// Its window is going to end: nothing can be asked about it any more.
pub fn chat_ended() {
    if let Some(desktop) = desktop().as_deref() {
        locked(&desktop.state).chat = None;
    }
}

fn listen(mut queue: EventQueue<Thread>, mut thread: Thread) {
    let end = thread.desktop.end.as_raw_fd();
    while queue.dispatch_pending(&mut thread).is_ok() && queue.flush().is_ok() {
        let Some(read) = queue.prepare_read() else { continue };
        let on = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut wait = [on(read.connection_fd().as_raw_fd()), on(end)];
        if unsafe { libc::poll(wait.as_mut_ptr(), 2, -1) } < 0 {
            continue; // (a signal)
        }
        if wait[1].revents != 0 {
            break;
        }
        // (another thread may have read it already: that is no error)
        let _ = read.read();
    }
}

struct Thread {
    desktop: Arc<Desktop>,
    changed: Box<dyn Fn() + Send>,
    drag: Option<Drag>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    _device: wl_data_device::WlDataDevice,
}

/// Something that is being dragged over one of the windows.
struct Drag {
    offer: WlDataOffer,
    files: Vec<PathBuf>,
}

delegate_noop!(Thread: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(Thread: ignore XdgActivationV1);
delegate_noop!(Thread: ignore OrgKdePlasmaShell);
delegate_noop!(Thread: ignore OrgKdePlasmaSurface);

impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, ()> for Thread {
    fn event(
        me: &mut Self,
        asked: &xdg_activation_token_v1::XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            asked.destroy();
            super::keep_token(Some(token));
            (me.changed)();
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Thread {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<wl_seat::WlSeat, ()> for Thread {
    fn event(me: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, handle: &QueueHandle<Self>) {
        // (one that is taken away is no longer good when there is another)
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event {
            if !has.contains(wl_seat::Capability::Keyboard) {
                me.keyboard.take().filter(|k| k.version() >= 3).inspect(|k| k.release());
            } else if me.keyboard.is_none() {
                me.keyboard = Some(seat.get_keyboard(handle, ()));
            }
            if !has.contains(wl_seat::Capability::Pointer) {
                me.pointer.take().filter(|p| p.version() >= 3).inspect(|p| p.release());
            } else if me.pointer.is_none() {
                me.pointer = Some(seat.get_pointer(handle, ()));
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Thread {
    fn event(me: &mut Self, _: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_pointer::Event::Button { serial, .. } = event {
            locked(&me.desktop.state).serial = serial;
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Thread {
    fn event(me: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let mut state = locked(&me.desktop.state);
        match event {
            wl_keyboard::Event::Enter { serial, surface, .. } => (state.serial, state.keyboard) = (serial, Some(surface)),
            wl_keyboard::Event::Key { serial, .. } => state.serial = serial,
            wl_keyboard::Event::Leave { .. } => state.keyboard = None,
            _ => {}
        }
    }
}

impl Dispatch<WlDataOffer, Formats> for Thread {
    fn event(_: &mut Self, _: &WlDataOffer, event: wl_data_offer::Event, formats: &Formats, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            locked(formats).push(mime_type);
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for Thread {
    fn event(me: &mut Self, _: &wl_data_device::WlDataDevice, event: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_data_device::Event;
        match event {
            Event::Selection { id } => {
                if let Some(old) = std::mem::replace(&mut locked(&me.desktop.state).clipboard, id) {
                    old.destroy();
                }
            }
            Event::Enter { serial, surface, id: Some(offer), .. } => {
                let closed = locked(&me.desktop.state).closed.contains(&surface.id().protocol_id());
                // (a link of a web page is in a list too)
                let files = if closed { vec![] } else { me.desktop.files(&offer) };
                // until it is accepted, the cursor says that it cannot be dropped
                offer.accept(serial, (!files.is_empty()).then(|| FILES.into()));
                if offer.version() >= 3 {
                    let how = if files.is_empty() { DndAction::None } else { DndAction::Copy };
                    offer.set_actions(how, how);
                }
                locked(&me.desktop.state).over = files.clone();
                me.drag = Some(Drag { offer, files });
                (me.changed)();
            }
            Event::Leave | Event::Drop => {
                locked(&me.desktop.state).over.clear();
                if let Some(Drag { offer, files }) = me.drag.take() {
                    if matches!(event, Event::Drop) && !files.is_empty() {
                        locked(&me.desktop.state).dropped.extend(files);
                        if offer.version() >= 3 {
                            offer.finish();
                        }
                    }
                    offer.destroy();
                }
                (me.changed)();
            }
            _ => {}
        }
    }

    event_created_child!(Thread, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, Formats::default()),
    ]);
}

fn has(offer: &WlDataOffer, format: &str) -> bool {
    offer.data::<Formats>().is_some_and(|f| locked(f).iter().any(|f| f == format))
}

fn text_format(offer: &WlDataOffer) -> Option<&'static str> {
    TEXTS.into_iter().find(|f| has(offer, f))
}

impl Desktop {
    /// Asks the program that has it, and waits. None: it did not answer, or it is too much.
    fn read(&self, offer: &WlDataOffer, format: &str) -> Option<Vec<u8>> {
        let mut ends = [0; 2];
        if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return None;
        }
        let [from, to] = ends.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });
        offer.receive(format.into(), to.as_fd());
        self.conn.flush().ok()?;
        drop(to);
        read_all(from, &self.end, PATIENCE, MOST)
    }

    fn files(&self, offer: &WlDataOffer) -> Vec<PathBuf> {
        let list = has(offer, FILES).then(|| self.read(offer, FILES)).flatten();
        list.map(|l| paths(&l)).unwrap_or_default()
    }
}

/// `patience`: the longest wait without anything new.
fn read_all(from: OwnedFd, end: &OwnedFd, patience: Duration, most: usize) -> Option<Vec<u8>> {
    let mut file = std::fs::File::from(from);
    let (mut out, mut part) = (vec![], vec![0; 64 << 10]);
    let mut last = Instant::now();
    loop {
        let mut wait = [file.as_raw_fd(), end.as_raw_fd()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        let left = patience.checked_sub(last.elapsed())?;
        if unsafe { libc::poll(wait.as_mut_ptr(), 2, left.as_millis() as i32 + 1) } <= 0 {
            continue;
        }
        if wait[1].revents != 0 {
            return None;
        }
        match file.read(&mut part).ok()? {
            0 => return Some(out),
            n => out.extend(&part[..n]),
        }
        if out.len() > most {
            return None;
        }
        last = Instant::now();
    }
}

/// The files of this computer in a list of addresses (RFC 2483): one per line, with a `#` before the comments.
fn paths(list: &[u8]) -> Vec<PathBuf> {
    let lines = list.split(|b| *b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l));
    lines.filter_map(|l| l.strip_prefix(b"file:")).filter_map(path).collect()
}

/// What goes after `file:` is `/path`, `///path` or `//this-computer/path`, with `%20` and the like.
fn path(address: &[u8]) -> Option<PathBuf> {
    let path = match address.strip_prefix(b"//") {
        Some(rest) => &rest[rest.iter().position(|b| *b == b'/')?..],
        None => address,
    };
    let mut out = Vec::with_capacity(path.len());
    let mut rest = path;
    while let Some((first, more)) = rest.split_first() {
        let code = (*first == b'%').then(|| more.get(..2)).flatten().filter(|h| h.iter().all(u8::is_ascii_hexdigit));
        let code = code.and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(code.unwrap_or(*first));
        rest = if code.is_some() { &more[2..] } else { more };
    }
    (out.first() == Some(&b'/') && !out.contains(&0)).then(|| OsString::from_vec(out).into())
}

/// Reads what is copied with `what`, if there is something.
fn copied<T>(what: impl FnOnce(&Desktop, &WlDataOffer) -> Option<T>) -> Option<T> {
    let place = desktop();
    let desktop = place.as_deref()?;
    let offer = locked(&desktop.state).clipboard.clone()?;
    what(desktop, &offer)
}

/// This and the two others wait for another program: not in the thread that draws.
pub fn clipboard_files() -> Vec<PathBuf> {
    copied(|d, o| Some(d.files(o))).unwrap_or_default()
}

/// The image that was copied, as PNG.
pub fn clipboard_image() -> Option<Vec<u8>> {
    copied(|d, o| is_image(o).then(|| d.read(o, IMAGE)).flatten()).filter(|png| !png.is_empty())
}

pub fn clipboard_text() -> Option<String> {
    let text = copied(|d, o| d.read(o, text_format(o)?))?;
    Some(String::from_utf8_lossy(&text).replace("\r\n", "\n")).filter(|t| !t.is_empty())
}

pub fn clipboard_has_files() -> bool {
    copied(|_, o| Some(has(o, FILES))).unwrap_or(false)
}

/// An image, and not a text that also comes as one (a table of a spreadsheet).
fn is_image(offer: &WlDataOffer) -> bool {
    has(offer, IMAGE) && text_format(offer).is_none()
}

pub fn clipboard_has_image() -> bool {
    copied(|_, o| Some(is_image(o))).unwrap_or(false)
}

pub fn clipboard_has_text() -> bool {
    copied(|_, o| Some(text_format(o).is_some())).unwrap_or(false)
}

/// The window being drawn has the keyboard, and it is the one of the chat or not: files can only be dropped on that one. (winit
/// does not say which surface is the one of each window, but Wayland says which one has the keyboard)
pub fn focused(chat: bool) {
    let place = desktop();
    let Some(desktop) = place.as_deref() else { return };
    let mut state = locked(&desktop.state);
    let Some(window) = state.keyboard.clone() else { return };
    if chat && window != desktop.main {
        state.closed.remove(&window.id().protocol_id());
        state.chat = Some(window);
    } else {
        state.closed.insert(window.id().protocol_id());
    }
}

/// The files that are over the window that takes them, and those just dropped on it.
pub fn dragged() -> (Vec<PathBuf>, Vec<PathBuf>) {
    let place = desktop();
    let Some(desktop) = place.as_deref() else { return Default::default() };
    let mut state = locked(&desktop.state);
    (state.over.clone(), std::mem::take(&mut state.dropped))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_list_of_files() {
        let list = "# from a program\r\nfile:///home/a/un%20a%C3%B1o.txt\r\nfile:///t/100%25%2\r\nhttps://example.com/x\r\nfile://localhost/b%2fc\nfile:/d\nfile://host\r\n\r\nfile:e\nfile:///f%00";
        let expected = ["/home/a/un año.txt", "/t/100%%2", "/b/c", "/d"].map(PathBuf::from);
        assert_eq!(paths(list.as_bytes()), expected);
        assert!(paths(b"").is_empty() && paths(b"file:").is_empty() && paths(b"file://").is_empty());
        // (a name does not have to be UTF-8)
        assert_eq!(paths(b"file:///%ff")[0].as_os_str().len(), 2);
    }

    fn event() -> OwnedFd {
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC) };
        assert!(fd >= 0);
        unsafe { OwnedFd::from_raw_fd(fd) }
    }

    #[test]
    fn shutdown_interrupts_pending_reads() {
        let place = Arc::new(RwLock::new(Some(event())));
        let worker = place.clone();
        let mut ends = [0; 2];
        assert_eq!(unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) }, 0);
        let [from, to] = ends.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });
        let mut writer = std::fs::File::from(to);
        writer.write_all(b"partial").unwrap();
        let reader = std::thread::spawn(move || {
            let guard = worker.read().unwrap();
            read_all(from, guard.as_ref().unwrap(), PATIENCE, MOST)
        });
        // Wait until the reader has consumed the prefix. Keep the sender open.
        let start = Instant::now();
        loop {
            let mut left = 0i32;
            assert_eq!(unsafe { libc::ioctl(writer.as_raw_fd(), libc::FIONREAD, &mut left) }, 0);
            if left == 0 {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(1));
            std::thread::yield_now();
        }
        let start = Instant::now();
        let end = disconnect(&place, |fd| fd).unwrap();
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(place.read().unwrap().is_none());
        assert_eq!(reader.join().unwrap(), None);
        // Shutdown also wins when the pipe is already readable.
        let (from, mut to) = std::os::unix::net::UnixStream::pair().unwrap();
        to.write_all(b"late").unwrap();
        drop(to);
        assert_eq!(read_all(from.into(), &end, PATIENCE, MOST), None);
    }

    #[test]
    fn reading_from_another_program() {
        let pipe = || {
            let mut ends = [0; 2];
            assert_eq!(unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) }, 0);
            ends.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) })
        };
        let end = event();
        let brief = Duration::from_millis(60);
        let [from, to] = pipe();
        let writer = std::thread::spawn(move || {
            let mut to = std::fs::File::from(to);
            // (longer than its patience in total, but never silent for so long; and more than a pipe holds)
            for _ in 0..5 {
                std::thread::sleep(Duration::from_millis(20));
                to.write_all(&[7; 50_000]).unwrap();
            }
        });
        assert_eq!(read_all(from, &end, brief * 10, MOST).map(|v| v.len()), Some(250_000));
        writer.join().unwrap();
        // one that says nothing, one that gives too much, and one that has nothing
        let [from, to] = pipe();
        assert_eq!(read_all(from, &end, brief, MOST), None);
        drop(to);
        let [from, to] = pipe();
        std::fs::File::from(to).write_all(&[1; 100]).unwrap();
        assert_eq!(read_all(from, &end, brief, 50), None);
        let [from, to] = pipe();
        drop(to);
        assert_eq!(read_all(from, &end, brief, MOST), Some(vec![]));
    }

    /// Without a desktop, all of it answers at once that there is nothing.
    #[test]
    fn without_wayland() {
        assert!(!ready() && clipboard_files().is_empty() && clipboard_image().is_none() && clipboard_text().is_none());
        assert!(!clipboard_has_files() && !clipboard_has_image() && !clipboard_has_text());
        focused(true);
        assert_eq!(dragged(), (vec![], vec![]));
        stop();
    }
}
