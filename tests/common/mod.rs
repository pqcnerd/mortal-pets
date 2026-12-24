#![allow(dead_code)]

use mortal_pet::lms::Lms;
use mortal_pet::pet::{Home, Pet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// A point in time for tests to start from: 2027-01-01 00:00 UTC.
pub const THEN: u64 = 1_798_761_600;

/// A fresh, empty home directory under Cargo's per-target temp directory.
pub fn home(label: &str) -> (Home, PathBuf) {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "{label}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    (Home::locate(Some(dir.clone())).unwrap(), dir)
}

/// A mayfly: 32 moments, quick to hatch.
pub fn mayfly(label: &str) -> Pet {
    home(label).0.hatch("May", Lms::H5, THEN).unwrap()
}
