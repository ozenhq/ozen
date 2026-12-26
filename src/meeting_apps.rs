//! Which meeting app a Windows process belongs to, from a list of processes. Pure: the caller reads the processes.
/// One running process: its id, its parent's id, and its exe name (e.g. `zoom.exe`).
pub struct Proc {
    pub pid: u32,
    pub parent: Option<u32>,
    pub name: String,
}

/// Meeting apps by exe name, in priority order: the first one with a running process wins when no mic holder decides.
const APPS: [(&str, &str); 7] = [
    ("zoom.exe", "Zoom"),
    ("ms-teams.exe", "Teams"),
    ("teams.exe", "Teams"),
    ("slack.exe", "Slack"),
    ("discord.exe", "Discord"),
    ("chrome.exe", "Chrome"),
    ("msedge.exe", "Edge"),
];
const MAX_STEPS: usize = 32; // bounds the walks: a parent cycle or a deep tree ends here

fn app_named(name: &str) -> Option<&'static str> {
    APPS.iter()
        .find(|(exe, _)| name.eq_ignore_ascii_case(exe))
        .map(|(_, app)| *app)
}

/// The app `pid` belongs to, and the pid of the app's root process. Walks up to the first listed exe (so a
/// `msedgewebview2.exe` under `ms-teams.exe` is Teams), then up while the parent has the same exe name.
pub fn app_of(procs: &[Proc], pid: u32) -> Option<(&'static str, u32)> {
    let get = |pid: u32| procs.iter().find(|p| p.pid == pid);
    let mut p = get(pid)?;
    // the recorder holds the mic too, and its parent has exited: that pid may belong to a meeting app by now
    if p.name.eq_ignore_ascii_case("rec.exe") {
        return None;
    }
    let mut steps = 0;
    let app = loop {
        if let Some(app) = app_named(&p.name) {
            break app;
        }
        steps += 1;
        if steps == MAX_STEPS {
            return None;
        }
        p = get(p.parent?)?;
    };
    for _ in 0..MAX_STEPS {
        match p.parent.and_then(get) {
            Some(parent) if parent.name.eq_ignore_ascii_case(&p.name) => p = parent,
            _ => break,
        }
    }
    Some((app, p.pid))
}

/// The meeting app to record: the first mic holder that belongs to one, else the first app in priority order that
/// has a running process (root pid).
pub fn pick(procs: &[Proc], mic_pids: &[u32]) -> Option<(&'static str, u32)> {
    mic_pids
        .iter()
        .find_map(|&pid| app_of(procs, pid))
        .or_else(|| {
            APPS.iter().find_map(|(exe, _)| {
                // the lowest root, not the first listed: the list's order changes from scan to scan
                procs
                    .iter()
                    .filter(|p| p.name.eq_ignore_ascii_case(exe))
                    .filter_map(|p| app_of(procs, p.pid))
                    .min_by_key(|&(_, root)| root)
            })
        })
}

#[cfg(test)]
#[path = "meeting_apps_tests.rs"]
mod tests;
