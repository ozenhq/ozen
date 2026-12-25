//! Bucket hashes kept between hellos (OFE-57, marks.rs).
use super::super::marks::Marks;
use super::tests::{Mac, at, folder};
use super::*;
use serde_json::json;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// Marks every synced file as last changed a minute ago, so a cache built now can trust them.
fn settle(dir: &Path) {
    for (_, f) in crate::crdt::SYNCED {
        if let Ok(file) = std::fs::File::options().write(true).open(dir.join(f)) {
            file.set_modified(SystemTime::now() - Duration::from_secs(60))
                .unwrap();
        }
    }
}

fn fresh(dir: &Path) -> (BTreeMap<Id, Mark>, Vec<u8>) {
    at(dir, || {
        let mut marks = Marks::default();
        let (m, h) = marks.current(VERSION, || {
            let all = records(&merge::read_synced(""), VERSION);
            all.iter().map(|(id, r)| (id.clone(), mark(r))).collect()
        });
        (m.clone(), h.to_vec())
    })
}

#[test]
fn cached_hashes_after_a_thousand_random_edits_equal_a_fresh_computation() {
    let d = folder(json!([]), json!({}));
    let mut m = Mac::new(d.path());
    let mut x: u64 = 7;
    for _ in 0..1000 {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        // same-size rewrites, appends and deletes, often within one timestamp tick
        let tags: serde_json::Map<String, Value> = (0..(x >> 60))
            .map(|i| {
                (
                    format!("k{i}"),
                    json!({"v": (x >> 40) % 9 + 1, "val": format!("{}", (x >> 33) % 7)}),
                )
            })
            .collect();
        std::fs::write(d.path().join("tags.json"), Value::Object(tags).to_string()).unwrap();
        // modified times in whole seconds, as on a filesystem with coarse timestamps: same-size
        // rewrites within a second then stat the same, and only the racy-clean check catches them
        let now = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        let tick = std::time::UNIX_EPOCH + Duration::from_secs(now.as_secs());
        let f = std::fs::File::options()
            .write(true)
            .open(d.path().join("tags.json"))
            .unwrap();
        f.set_modified(tick).unwrap();
        let cached = at(d.path(), || {
            let (marks, hashes) = m.s.ours();
            (marks.clone(), hashes.to_vec())
        });
        assert_eq!(cached, fresh(d.path()));
    }
}

#[test]
fn a_hello_with_nothing_changed_reads_no_file() {
    let d = folder(
        json!([{"id": "1@a", "v": 1, "t": 1.0, "text": "hi"}]),
        json!({}),
    );
    let mut m = Mac::new(d.path());
    settle(d.path());
    m.hello();
    let reads = m.s.marks.reads;
    m.hello();
    m.hello();
    assert_eq!(m.s.marks.reads, reads, "no file read again");
    // a change shows: the files are read once more
    std::fs::write(
        d.path().join("tags.json"),
        json!({"x": {"v": 1, "val": "Dana"}}).to_string(),
    )
    .unwrap();
    m.hello();
    assert_eq!(m.s.marks.reads, reads + 1);
}

/// CPU time this thread has used so far.
#[cfg(unix)]
fn thread_cpu_time() -> Duration {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: ts is a valid, writable timespec for the duration of the call
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    assert_eq!(rc, 0, "clock_gettime(CLOCK_THREAD_CPUTIME_ID) failed");
    Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
}

#[cfg(unix)]
#[test]
fn a_hello_on_fifty_thousand_lines_with_nothing_changed_is_fast() {
    let rows: Vec<Value> = (0..50_000)
        .map(|i| json!({"id": format!("{i}@a"), "v": 1, "t": i as f64, "text": "a line of a meeting"}))
        .collect();
    let d = folder(Value::Array(rows), json!({}));
    let mut m = Mac::new(d.path());
    settle(d.path());
    m.hello(); // reads and hashes 50k lines once
    // CPU time counts hello's own work, not time waiting for a core, so a loaded parallel suite cannot
    // fail it while a real slowdown still does. Five runs; the fastest is checked (about 3 ms alone).
    let took: Vec<Duration> = (0..5)
        .map(|_| {
            let started = thread_cpu_time();
            m.hello();
            thread_cpu_time() - started
        })
        .collect();
    eprintln!("hello on 50k lines, nothing changed, 5 runs of CPU time: {took:?}");
    let fastest = took.iter().min().copied().unwrap_or_default();
    // debug builds are much slower, so the bound is release-only
    if !cfg!(debug_assertions) {
        assert!(fastest < Duration::from_millis(25), "{took:?}");
    }
}

#[test]
fn a_change_of_protocol_version_recomputes_the_marks() {
    let d = folder(
        json!([{"id": "1@a", "v": 1, "t": 1.0, "text": "hi"}]),
        json!({}),
    );
    settle(d.path());
    at(d.path(), || {
        let mut marks = Marks::default();
        let mut computed = vec![];
        for v in [2, 2, 1] {
            marks.current(v, || {
                computed.push(v);
                BTreeMap::new()
            });
        }
        assert_eq!(
            computed,
            [2, 1],
            "the same files at another version are hashed again"
        );
    });
}
