//! Kill the program at arbitrary points, over and over, and check the one
//! property that matters: no leaf ever signs twice.
//!
//! Moments may be lost. A process killed after the counter moved and before the
//! signature was written leaves a leaf that nobody will ever see used. That is
//! the failure the ordering in `Pet::live` is designed to have.

mod common;

use mortal_pet::lms::Lms;
use mortal_pet::record::{Record, Verdict};
use mortal_pet::render::View;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
#[cfg(unix)]
fn killing_it_mid_moment_never_reuses_a_leaf() {
    let (home, dir) = common::home("crash");
    let pet = home.hatch("Crash", Lms::H10, common::THEN).unwrap();
    let feed = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mortal-pet"));
        command.arg("feed").env("MORTAL_PET_HOME", &dir).env_remove("MORTAL_PET");
        command.stdout(Stdio::null()).stderr(Stdio::null());
        command
    };

    // How long an undisturbed moment takes here, to aim the kills inside it.
    let started = Instant::now();
    assert!(feed().status().unwrap().success());
    let whole = started.elapsed().as_micros() as u64;

    let rounds = 120;
    let mut seed = 0x9e3779b97f4a7c15u64;
    let (mut killed, mut finished) = (0, 0);
    for _ in 0..rounds {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let delay = (seed >> 33) % (whole + whole / 4).max(1);
        let mut child = feed().spawn().unwrap();
        std::thread::sleep(Duration::from_micros(delay));
        let _ = child.kill();
        match child.wait().unwrap().success() {
            true => finished += 1,
            false => killed += 1,
        }
    }
    assert!(feed().status().unwrap().success(), "it should still work after all that");

    let key = pet.key().unwrap().expect("the key file survived");
    let record = Record::read(&pet).unwrap();
    let view = View { record: &record, key: Some(&key), now: common::THEN };
    let (seen, lost) = (record.count(Verdict::Authentic) as u32, view.lost());
    eprintln!("{rounds} rounds: {killed} killed, {finished} finished; {seen} moments seen, {lost} lost");

    assert!(record.contested().is_empty(), "a leaf signed twice: {:?}", record.contested());
    assert_eq!(record.count(Verdict::Rejected), 0, "a line of the record was damaged");
    assert_eq!(seen + lost, key.next, "every spent leaf is either seen once or lost");
    assert_eq!(view.forgotten(), 0, "the key is never behind the record");
    assert!(seen >= finished + 2);
    let leftovers: Vec<_> = std::fs::read_dir(pet.dir())
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.contains(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "half-written files left behind: {leftovers:?}");
}
