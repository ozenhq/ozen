//! Which meeting app is using the microphone right now. macOS: Core Audio's per-process objects (14.2+). Windows:
//! WASAPI's capture sessions. The menu bar's Meetings mode records while one is. ozen's own capture shows up as
//! com.apple.replayd (macOS), so it never counts as a meeting.
#[cfg(windows)]
use super::meeting_apps::{self, Proc};
#[cfg(target_os = "macos")]
use std::ffi::c_void;

/// Meeting apps by bundle id prefix. Chrome covers Google Meet; FaceTime calls capture via avconferenced.
#[cfg(target_os = "macos")]
const MEETING_APPS: [(&str, &str); 7] = [
    ("us.zoom", "Zoom"),
    ("com.google.Chrome", "Chrome"),
    ("com.microsoft.teams", "Teams"),
    ("com.tinyspeck.slackmacgap", "Slack"),
    ("com.apple.FaceTime", "FaceTime"),
    ("com.apple.avconferenced", "FaceTime"),
    ("com.hnc.Discord", "Discord"),
];

#[cfg(target_os = "macos")]
const fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}
#[cfg(target_os = "macos")]
const SYSTEM_OBJECT: u32 = 1;
#[cfg(target_os = "macos")]
const SCOPE_GLOBAL: u32 = fourcc(b"glob");
#[cfg(target_os = "macos")]
const PROCESS_OBJECT_LIST: u32 = fourcc(b"prs#");
#[cfg(target_os = "macos")]
const IS_RUNNING_INPUT: u32 = fourcc(b"piri");
#[cfg(target_os = "macos")]
const BUNDLE_ID: u32 = fourcc(b"pbid");
#[cfg(target_os = "macos")]
const UTF8: u32 = 0x0800_0100; // kCFStringEncodingUTF8

#[cfg(target_os = "macos")]
#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32, // kAudioObjectPropertyElementMain
}

#[cfg(target_os = "macos")]
#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyDataSize(
        obj: u32,
        addr: *const Address,
        qsize: u32,
        q: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        obj: u32,
        addr: *const Address,
        qsize: u32,
        q: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
}

#[cfg(target_os = "macos")]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringGetCString(s: *const c_void, buf: *mut u8, size: isize, encoding: u32) -> u8;
    fn CFRelease(obj: *const c_void);
}

#[cfg(target_os = "macos")]
fn get<T>(obj: u32, selector: u32, out: &mut T) -> bool {
    let addr = Address {
        selector,
        scope: SCOPE_GLOBAL,
        element: 0,
    };
    let mut size = size_of::<T>() as u32;
    // SAFETY: `out` is a valid T and `size` is its size; Core Audio writes at most that many bytes.
    unsafe {
        AudioObjectGetPropertyData(
            obj,
            &addr,
            0,
            std::ptr::null(),
            &mut size,
            out as *mut T as *mut c_void,
        ) == 0
    }
}

#[cfg(target_os = "macos")]
fn bundle_id(process: u32) -> String {
    let mut s: *const c_void = std::ptr::null();
    if !get(process, BUNDLE_ID, &mut s) || s.is_null() {
        return String::new();
    }
    let mut buf = [0u8; 512];
    // SAFETY: `s` is a CFString Core Audio returned retained (+1); we copy it out, then release it once.
    let ok = unsafe { CFStringGetCString(s, buf.as_mut_ptr(), buf.len() as isize, UTF8) } != 0;
    unsafe { CFRelease(s) };
    if !ok {
        return String::new();
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

#[cfg(target_os = "macos")]
/// The meeting app (Zoom, Chrome, ...) that has a process capturing the microphone, if any.
pub fn meeting_app() -> Option<&'static str> {
    let addr = Address {
        selector: PROCESS_OBJECT_LIST,
        scope: SCOPE_GLOBAL,
        element: 0,
    };
    let mut size = 0u32;
    // SAFETY: plain out-parameters.
    if unsafe {
        AudioObjectGetPropertyDataSize(SYSTEM_OBJECT, &addr, 0, std::ptr::null(), &mut size)
    } != 0
    {
        return None;
    }
    let mut ids = vec![0u32; size as usize / size_of::<u32>()];
    // SAFETY: `ids` holds `size` bytes.
    let got = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &addr,
            0,
            std::ptr::null(),
            &mut size,
            ids.as_mut_ptr() as *mut c_void,
        )
    };
    if got != 0 {
        return None;
    }
    ids.truncate(size as usize / size_of::<u32>());
    ids.into_iter()
        .filter(|&id| {
            let mut running = 0u32;
            get(id, IS_RUNNING_INPUT, &mut running) && running != 0
        })
        .find_map(|id| app_of(&bundle_id(id)))
}

#[cfg(target_os = "macos")]
fn app_of(bundle: &str) -> Option<&'static str> {
    MEETING_APPS
        .iter()
        .find(|(prefix, _)| bundle.starts_with(prefix))
        .map(|(_, app)| *app)
}

/// Logs `msg` the first time only: detection runs every few seconds.
#[cfg(windows)]
pub fn log_once(msg: String) {
    static SEEN: std::sync::Mutex<std::collections::BTreeSet<String>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    if SEEN.lock().unwrap().insert(msg.clone()) {
        eprintln!("{msg}");
    }
}

/// The processes with an active capture session on any input device: the ones using a microphone now.
#[cfg(windows)]
fn capturing_pids() -> Vec<u32> {
    use wasapi::{DeviceEnumerator, Direction, SessionState};
    if let Err(e) = wasapi::initialize_mta().ok() {
        log_once(format!("COM did not start: {e}"));
    }
    let mut pids = vec![];
    let devices = DeviceEnumerator::new().and_then(|e| e.get_device_collection(Direction::Capture));
    let devices = match devices {
        Ok(d) => d,
        Err(e) => {
            log_once(format!(
                "can't list microphones, so meeting detection is off: {e}"
            ));
            return pids;
        }
    };
    for i in 0..devices.get_nbr_devices().unwrap_or(0) {
        let Ok(sessions) = devices
            .get_device_at_index(i)
            .and_then(|d| d.get_iaudiosessionmanager())
            .and_then(|m| m.get_audiosessionenumerator())
        else {
            log_once("a microphone's sessions can't be read, so a meeting on it is missed".into());
            continue;
        };
        for j in 0..sessions.get_count().unwrap_or(0) {
            let Ok(s) = sessions.get_session(j) else {
                continue;
            };
            if matches!(s.get_state(), Ok(SessionState::Active))
                && let Ok(pid) = s.get_process_id()
            {
                pids.push(pid);
            }
        }
    }
    pids
}

/// Every running process, with the fields `meeting_apps` reads.
#[cfg(windows)]
fn processes() -> Vec<Proc> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    sys.processes()
        .iter()
        .map(|(pid, p)| Proc {
            pid: pid.as_u32(),
            parent: p.parent().map(sysinfo::Pid::as_u32),
            name: p.name().to_string_lossy().into_owned(),
        })
        .collect()
}

/// The meeting app (Zoom, Teams, ...) with a process capturing the microphone, if any.
#[cfg(windows)]
#[allow(dead_code)] // `ozen mic` uses it; the recorder does not
pub fn meeting_app() -> Option<&'static str> {
    let procs = processes();
    capturing_pids()
        .into_iter()
        .find_map(|pid| meeting_apps::app_of(&procs, pid))
        .map(|(app, _)| app)
}

/// The meeting app to record, and its root pid: the one holding the microphone, else one that is running.
#[cfg(windows)]
#[allow(dead_code)] // the Windows recorder calls it; `ozen mic` only needs meeting_app
pub fn meeting() -> Option<(&'static str, u32)> {
    let mut holders = capturing_pids();
    // not the recorder itself: its parent has exited, and Windows may have given that pid to a meeting app
    holders.retain(|&pid| pid != std::process::id());
    meeting_apps::pick(&processes(), &holders)
}

#[cfg(all(test, target_os = "macos"))]
#[path = "mic_tests.rs"]
mod tests;
