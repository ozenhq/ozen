//! The Windows tray icon: a state icon, the menu, and the Win32 loop that keeps both current. Windows only.
//! A background thread polls the CLI. The loop on the main thread applies the latest state on a timer, because
//! the menu items belong to that thread. Commands run on their own threads, never on the loop.
use super::cli::read;
use super::{log, ozen_run};
use crate::error::{self, NoTray};
use crate::panel;
use serde_json::Value;
use std::fmt::Display;
use std::iter::once;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MB_ICONWARNING, MSG, MessageBoxW, SW_SHOWNORMAL, SetTimer,
    TranslateMessage, WM_TIMER,
};

const ICON: u32 = 32; // pixels, square
const TICK_MS: u32 = 500; // how often the loop applies the latest state and reads the menu

/// What the tray shows: the CLI's state word, whether there are warnings, and the panel's buttons.
#[derive(Clone, PartialEq)]
struct View {
    status: String,
    warning: bool,
    controls: Value,
}

/// Each kind has its own shape, so the state does not depend on colour alone.
#[derive(Clone, Copy)]
enum Kind {
    Idle,
    Recording,
    Paused,
    Processing,
    Warning,
}

impl View {
    fn kind(&self) -> Kind {
        match (self.warning, self.status.as_str()) {
            (true, _) => Kind::Warning,
            (_, "recording") => Kind::Recording,
            (_, "paused") => Kind::Paused,
            (_, "processing" | "stopping") => Kind::Processing,
            _ => Kind::Idle,
        }
    }

    fn state(&self) -> &'static str {
        match (self.kind(), self.status.as_str()) {
            (Kind::Warning, "recording") => "Recording, needs attention",
            (Kind::Warning, "paused") => "Paused, needs attention",
            (Kind::Warning, "processing") => "Processing, needs attention",
            (Kind::Warning, _) => "Needs attention: open the panel",
            (_, "recording") => "Recording",
            (_, "paused") => "Paused",
            (_, "processing") => "Processing",
            (_, "stopping") => "Stopping",
            _ => "Stopped",
        }
    }
}

impl Kind {
    fn covers(self, dx: f32, dy: f32) -> bool {
        let d = dx.hypot(dy);
        match self {
            Kind::Idle => (9.0..=14.0).contains(&d), // ring
            Kind::Recording => d <= 12.0,            // disc
            Kind::Paused => dy.abs() <= 10.0 && (3.0..=9.0).contains(&dx.abs()), // two bars
            Kind::Processing => dy.abs() <= 12.0 && dx.abs() <= (dy + 12.0) * 0.5, // triangle, point up
            Kind::Warning => dx.abs() + dy.abs() <= 13.0,                          // diamond
        }
    }

    fn colour(self) -> [u8; 3] {
        match self {
            Kind::Idle => [120, 120, 120],
            Kind::Recording => [210, 40, 40],
            Kind::Paused => [230, 150, 0],
            Kind::Processing => [40, 100, 220],
            Kind::Warning => [190, 0, 190],
        }
    }
}

fn icon(kind: Kind) -> Icon {
    let [r, g, b] = kind.colour();
    let mut rgba = Vec::with_capacity(4 * (ICON * ICON) as usize);
    for y in 0..ICON {
        for x in 0..ICON {
            let c = ICON as f32 / 2.0;
            let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            rgba.extend(if kind.covers(dx, dy) {
                [r, g, b, 255]
            } else {
                [0; 4]
            });
        }
    }
    Icon::from_rgba(rgba, ICON, ICON).expect("a square RGBA icon")
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(once(0)).collect()
}

/// A failure the person must see: the tray has no other place for a message. `logged` goes to the log, not `text`.
fn alert(text: &str, logged: impl Display) {
    log::error(logged);
    let (text, title) = (wide(&format!("{text} (◕‿◕)")), wide("Ozen"));
    // SAFETY: both strings are NUL terminated and live through the call
    unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONWARNING) };
}

/// A failure that stops the panel: logged, shown in a box (the terminal may be closed), then exit 1.
pub fn fatal(why: &error::App) -> ! {
    alert(&why.to_string(), why);
    std::process::exit(1)
}

/// Opens `url` in the default browser. ShellExecuteW starts it directly: no cmd.exe, no shell.
pub fn open(url: &str) {
    let (verb, file) = (wide("open"), wide(url));
    // SAFETY: both strings are NUL terminated and live through the call
    let done = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    // 32 or less is ShellExecuteW's way to say it failed
    if done as usize <= 32 {
        let (url, code) = (url.to_string(), done as usize);
        thread::spawn(move || {
            // the URL holds the token: it is shown in the box, never logged
            alert(
                &format!("Ozen could not open your browser. Open this address yourself: {url}"),
                error::App::NoBrowser(code),
            );
        });
    }
}

/// The CLI's state, read on the poll thread. A failed read shows as needing attention, never as the old state.
fn view() -> View {
    // read apart: a failed health check must not disable Stop
    let status = read(&["status"]).map_err(log::warn).unwrap_or_default();
    let warning = read(&["health"])
        .map_err(log::warn)
        .map_or(true, |h| !h.is_empty())
        || status.is_empty();
    View {
        controls: panel::controls_json(&status, false),
        status,
        warning,
    }
}

/// Runs one command and tells the person when it fails.
fn run_command(name: &str) -> bool {
    let detail = match ozen_run(&[name]) {
        Ok(out) if out.ok => return true,
        Ok(out) => out.message(),
        Err(e) => e.to_string(),
    };
    let text = error::App::Command(name.to_string()).to_string();
    alert(&text, format_args!("ozen {name}: {detail}"));
    false
}

/// Runs one command off the loop; the poll shows the result.
fn background(name: &'static str) {
    thread::spawn(move || {
        run_command(name);
    });
}

struct Tray {
    icon: TrayIcon,
    status: MenuItem,
    start: MenuItem,
    pause: MenuItem,
    stop: MenuItem,
    url: String,
    latest: Arc<Mutex<Option<View>>>,
    applied: Option<View>,
    /// Set by Quit: `ozen stop` runs on a thread and sets the flag when it has finished.
    quitting: Option<Arc<AtomicBool>>,
}

impl Tray {
    /// One timer step: menu clicks, then the newest state. False when the loop should end.
    fn tick(&mut self) -> bool {
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            self.act(event.id.as_ref());
        }
        if let Some(v) = self.latest.lock().ok().and_then(|l| l.clone())
            && self.applied.as_ref() != Some(&v)
        {
            self.apply(&v);
            self.applied = Some(v);
        }
        !self
            .quitting
            .as_ref()
            .is_some_and(|done| done.load(Ordering::SeqCst))
    }

    fn act(&mut self, id: &str) {
        match id {
            "start" => background("start"),
            "pause" => background("pause"),
            "stop" => background("stop"),
            "open" => open(&self.url),
            "quit"
                if self
                    .quitting
                    .as_ref()
                    .is_none_or(|q| Arc::strong_count(q) == 1) =>
            {
                let done = Arc::new(AtomicBool::new(false));
                let flag = done.clone();
                thread::spawn(move || {
                    // a failed stop keeps the tray: recording may still run
                    if run_command("stop") {
                        flag.store(true, Ordering::SeqCst);
                    }
                });
                self.quitting = Some(done);
            }
            _ => {}
        }
    }

    fn apply(&self, v: &View) {
        let state = v.state();
        if let Err(e) = self.icon.set_icon(Some(icon(v.kind()))) {
            log::warn(format_args!("tray icon: {e}"));
        }
        if let Err(e) = self.icon.set_tooltip(Some(format!("Ozen: {state}"))) {
            log::warn(format_args!("tray tooltip: {e}"));
        }
        self.status.set_text(state);
        self.start
            .set_text(v.controls["start"]["title"].as_str().unwrap_or("Start"));
        self.start
            .set_enabled(v.controls["start"]["enabled"] == true);
        self.pause
            .set_enabled(v.controls["pause"]["enabled"] == true);
        self.stop.set_enabled(v.controls["stop"]["enabled"] == true);
    }
}

/// Shows the tray icon and runs its loop until Quit. Err when the icon cannot be made. `shown` runs once the icon exists.
pub fn run(url: &str, shown: &mut dyn FnMut()) -> Result<(), NoTray> {
    let status = MenuItem::with_id("status", "Stopped", false, None);
    let start = MenuItem::with_id("start", "Start", true, None);
    let pause = MenuItem::with_id("pause", "Pause", false, None);
    let stop = MenuItem::with_id("stop", "Stop", false, None);
    let open_item = MenuItem::with_id("open", "Open panel", true, None);
    let quit = MenuItem::with_id("quit", "Quit", true, None);
    let menu = Menu::new();
    let (sep, sep2) = (
        PredefinedMenuItem::separator(),
        PredefinedMenuItem::separator(),
    );
    menu.append_items(&[
        &status, &start, &pause, &stop, &sep, &open_item, &sep2, &quit,
    ])
    .map_err(|e| NoTray(e.to_string()))?;
    let built = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Ozen: Stopped")
        .with_icon(icon(Kind::Idle))
        .build()
        .map_err(|e| NoTray(e.to_string()))?;
    shown();

    let latest = Arc::new(Mutex::new(None));
    let poller = latest.clone();
    thread::spawn(move || {
        loop {
            let v = view();
            if let Ok(mut slot) = poller.lock() {
                *slot = Some(v);
            }
            thread::sleep(Duration::from_secs(2));
        }
    });

    let mut tray = Tray {
        icon: built,
        status,
        start,
        pause,
        stop,
        url: url.to_string(),
        latest,
        applied: None,
        quitting: None,
    };
    unsafe { SetTimer(null_mut(), 1, TICK_MS, None) };
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        if msg.message == WM_TIMER && !tray.tick() {
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
