use super::*;

fn p(pid: u32, parent: Option<u32>, name: &str) -> Proc {
    Proc {
        pid,
        parent,
        name: name.into(),
    }
}

#[test]
fn webview_under_teams_is_teams() {
    let procs = [
        p(1, None, "explorer.exe"),
        p(10, Some(1), "ms-teams.exe"),
        p(11, Some(10), "msedgewebview2.exe"),
    ];
    assert_eq!(app_of(&procs, 11), Some(("Teams", 10)));
}

#[test]
fn chrome_tree_resolves_to_its_browser_root() {
    let procs = [
        p(1, None, "explorer.exe"),
        p(20, Some(1), "chrome.exe"), // browser process: the root
        p(21, Some(20), "chrome.exe"),
        p(22, Some(21), "chrome.exe"), // a renderer
    ];
    assert_eq!(app_of(&procs, 22), Some(("Chrome", 20)));
    assert_eq!(app_of(&procs, 1), None);
}

#[test]
fn mic_holder_beats_priority() {
    let procs = [
        p(1, None, "explorer.exe"),
        p(10, Some(1), "zoom.exe"), // first in table order, but not using the mic
        p(30, Some(1), "discord.exe"),
    ];
    assert_eq!(pick(&procs, &[30]), Some(("Discord", 30)));
    assert_eq!(pick(&procs, &[]), Some(("Zoom", 10)));
}

#[test]
fn falls_back_to_first_running_app_in_table_order() {
    let procs = [
        p(1, None, "explorer.exe"),
        p(40, Some(1), "msedge.exe"),
        p(50, Some(1), "slack.exe"),
    ];
    assert_eq!(pick(&procs, &[]), Some(("Slack", 50)));
    assert_eq!(pick(&procs, &[99]), Some(("Slack", 50))); // a mic holder ozen doesn't know
}

#[test]
fn none_when_no_meeting_app_runs() {
    let procs = [p(1, None, "explorer.exe"), p(2, Some(1), "notepad.exe")];
    assert_eq!(pick(&procs, &[2]), None);
    assert_eq!(pick(&[], &[]), None);
}

#[test]
fn names_match_case_insensitively() {
    let procs = [p(1, None, "explorer.exe"), p(2, Some(1), "ZOOM.EXE")];
    assert_eq!(app_of(&procs, 2), Some(("Zoom", 2)));
}

#[test]
fn a_parent_cycle_ends_without_hanging() {
    let procs = [p(1, Some(2), "a.exe"), p(2, Some(1), "b.exe")];
    assert_eq!(app_of(&procs, 1), None);
    assert_eq!(pick(&procs, &[1]), None);
}

#[test]
fn copes_with_500_processes() {
    // 498 unrelated processes in a chain, a Zoom under an unlisted parent, and a lone Teams.
    let mut procs: Vec<Proc> = (1..=498)
        .map(|i| p(i, Some(i.saturating_sub(1)), "svc.exe"))
        .collect();
    procs.push(p(499, Some(480), "zoom.exe"));
    procs.push(p(500, None, "ms-teams.exe"));
    assert_eq!(app_of(&procs, 498), None); // a chain of unlisted processes: no app, and the walk stops
    assert_eq!(pick(&procs, &[]), Some(("Zoom", 499)));
    assert_eq!(pick(&procs, &[500]), Some(("Teams", 500)));
}

#[test]
fn two_trees_of_one_app_pick_the_same_root_in_any_order() {
    // the second tree's child has the lowest pid: the root decides, not the process
    let mut procs = vec![
        p(60, None, "chrome.exe"),
        p(10, Some(60), "chrome.exe"),
        p(20, None, "chrome.exe"),
    ];
    assert_eq!(pick(&procs, &[]), Some(("Chrome", 20)));
    procs.reverse();
    assert_eq!(pick(&procs, &[]), Some(("Chrome", 20)));
}

#[test]
fn the_recorder_is_never_a_meeting_app() {
    let procs = [p(5, None, "chrome.exe"), p(9, Some(5), "rec.exe")];
    assert_eq!(app_of(&procs, 9), None);
}
