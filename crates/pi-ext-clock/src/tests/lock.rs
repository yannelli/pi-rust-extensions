use std::collections::BTreeMap;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::lock::{FileLock, load_json, read_json, update_json};

const TIMEOUT: Duration = Duration::from_secs(30);

#[test]
fn second_holder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/state.lock");
    let (held_tx, held_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let holder = {
        let path = path.clone();
        thread::spawn(move || {
            let lock = FileLock::try_acquire(&path).unwrap().expect("first lock");
            held_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            drop(lock);
        })
    };
    held_rx.recv().unwrap();
    let contender = {
        let path = path.clone();
        thread::spawn(move || FileLock::try_acquire(&path).unwrap().is_none())
    };
    assert!(
        contender.join().unwrap(),
        "second try_acquire must return None"
    );
    let timed_out = FileLock::acquire(&path, Duration::from_millis(50)).unwrap_err();
    assert_eq!(timed_out.kind(), std::io::ErrorKind::TimedOut);
    release_tx.send(()).unwrap();
    holder.join().unwrap();
    assert!(FileLock::try_acquire(&path).unwrap().is_some());
    assert!(FileLock::acquire(&path, TIMEOUT).is_ok());
}

#[test]
fn concurrent_updates_are_serialized() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("counter.json");
    let workers: Vec<_> = (0..8)
        .map(|_| {
            let path = path.clone();
            thread::spawn(move || {
                for _ in 0..50 {
                    update_json(&path, TIMEOUT, |count: &mut u64| {
                        *count += 1;
                        (true, ())
                    })
                    .unwrap();
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    assert_eq!(read_json::<u64>(&path), 400);
}

#[test]
fn update_returns_output_and_skips_unchanged_writes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.json");
    let seen = update_json(&path, TIMEOUT, |map: &mut BTreeMap<String, u32>| {
        (false, map.len())
    });
    assert_eq!(seen.unwrap(), 0);
    assert!(!path.exists(), "no write when f returns false");
    let written = update_json(&path, TIMEOUT, |map: &mut BTreeMap<String, u32>| {
        map.insert("a".into(), 1);
        (true, "done")
    });
    assert_eq!(written.unwrap(), "done");
    let map: BTreeMap<String, u32> = read_json(&path);
    assert_eq!(map.get("a"), Some(&1));
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn read_json_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.json");
    assert_eq!(read_json::<u64>(&path), 0);
    std::fs::write(&path, "{not json").unwrap();
    assert_eq!(read_json::<u64>(&path), 0);
    std::fs::write(&path, "42").unwrap();
    assert_eq!(read_json::<u64>(&path), 42);
}

#[test]
fn update_json_refuses_a_damaged_file_and_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.json");
    std::fs::write(&path, "{not json").unwrap();
    let err = update_json(&path, TIMEOUT, |n: &mut u64| {
        *n += 1;
        (true, ())
    })
    .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert!(
        err.to_string().contains("state.json is not valid JSON"),
        "{err}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{not json");
    assert_eq!(
        load_json::<u64>(&dir.path().join("missing.json")).unwrap(),
        0
    );
}
