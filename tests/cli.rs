//! The binary, run the way a person would run it.

mod common;

use std::path::Path;
use std::process::{Command, Output};

fn run(home: &Path, args: &[&str]) -> (String, Output) {
    let output = Command::new(env!("CARGO_BIN_EXE_mortal-pet"))
        .args(args)
        .env("MORTAL_PET_HOME", home)
        .env("NO_COLOR", "1")
        .env_remove("FORCE_COLOR")
        .env_remove("MORTAL_PET")
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
    (text, output)
}

fn ok(home: &Path, args: &[&str]) -> String {
    let (text, output) = run(home, args);
    assert!(output.status.success(), "mortal-pet {args:?} failed:\n{text}");
    text
}

#[test]
fn from_hatching_to_the_grave() {
    let (_, home) = common::home("cli-life");
    assert!(ok(&home, &[]).contains("mortal-pet hatch"));
    assert!(ok(&home, &["hatch", "Dot", "--mayfly"]).contains("Dot hatched, with 32 moments."));
    assert!(ok(&home, &[]).contains("0 of 32 moments lived"));

    let fed = ok(&home, &["feed", "strawberries"]);
    assert!(fed.contains("Dot was fed strawberries."), "{fed}");
    assert!(fed.contains("Leaf 0 is spent"), "{fed}");
    assert!(fed.contains("1 of 32 moments lived · 31 left"), "{fed}");

    for _ in 0..30 {
        ok(&home, &["walk"]);
    }
    let last = ok(&home, &["cuddle"]);
    assert!(last.contains("That was Dot's last moment."), "{last}");
    assert!(last.contains("RIP"), "{last}");

    let (text, output) = run(&home, &["feed"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(text.contains("Dot has no moments left."), "{text}");

    assert!(ok(&home, &["verify"]).contains("32  authentic"));
    assert!(ok(&home, &["list"]).contains("lived all 32 moments"));
    assert!(ok(&home, &["log", "--all"]).contains("fed strawberries"));
}

#[test]
fn the_tragedy() {
    let (_, home) = common::home("cli-tragedy");
    ok(&home, &["hatch", "Dot", "--mayfly"]);
    ok(&home, &["feed"]);
    assert!(ok(&home, &["twin"]).contains("cannot add one"));
    let (_, output) = run(&home, &["twin", "bit", "the", "mail", "carrier"]);
    assert_eq!(output.status.code(), Some(1), "nothing to forge from yet");

    ok(&home, &["backup"]);
    // The deeds differ, so each relived moment is a new signature from leaf 1.
    for place in ["north", "south", "east", "west", "home"] {
        ok(&home, &["walk", place]);
        assert!(ok(&home, &["restore"]).contains("as it was after 1 moment."));
    }
    let status = ok(&home, &[]);
    assert!(status.contains("Dot does not remember its last moment. The world does."), "{status}");
    assert!(status.contains("1 moment was lived twice."), "{status}");
    assert!(status.contains("@W@"), "the twin should be on screen:\n{status}");

    assert!(ok(&home, &["twin"]).contains("5x"));
    let forged = ok(&home, &["twin", "bit", "the", "mail", "carrier"]);
    assert!(forged.contains("no private key"), "{forged}");

    let (text, output) = run(&home, &["verify"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(text.contains("6  contested"), "{text}");
    assert!(text.contains("bit the mail carrier"), "{text}");
    assert!(!text.contains("rejected"), "{text}");
}

#[test]
fn export_writes_what_other_verifiers_read() {
    let (_, home) = common::home("cli-export");
    ok(&home, &["hatch", "Dot", "--mayfly"]);
    ok(&home, &["feed"]);
    let out = home.join("out");
    ok(&home, &["export", "1", out.to_str().unwrap()]);

    let read = |suffix: &str| std::fs::read(out.join(format!("dot-1.{suffix}"))).unwrap();
    assert_eq!(read("lms.pub").len(), 56);
    assert_eq!(read("lms.sig").len(), 1292);
    assert_eq!(read("hss.pub"), [&[0, 0, 0, 1][..], &read("lms.pub")].concat());
    assert_eq!(read("hss.sig"), [&[0, 0, 0, 0][..], &read("lms.sig")].concat());
    assert!(read("msg").starts_with(b"mortal-pet/1\n"));
    assert!(hbs_lms::verify::<hbs_lms::Sha256_256>(&read("msg"), &read("hss.sig"), &read("hss.pub")).is_ok());

    let (_, output) = run(&home, &["export", "7"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn several_pets() {
    let (_, home) = common::home("cli-several");
    ok(&home, &["hatch", "Ada", "--mayfly"]);
    ok(&home, &["hatch", "Bo", "--mayfly"]);
    let (text, output) = run(&home, &["feed"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(text.contains("--pet") && text.contains("Ada") && text.contains("Bo"), "{text}");
    assert!(ok(&home, &["--pet", "bo", "feed"]).contains("Bo was fed."));
    assert!(ok(&home, &["--pet", "Ada"]).contains("0 of 32 moments lived"));
    let (_, output) = run(&home, &["--pet", "Cy", "feed"]);
    assert_eq!(output.status.code(), Some(2));
    let (_, output) = run(&home, &["frobnicate"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn a_record_travels_and_a_stranger_forges_from_it() {
    let (_, owner) = common::home("cli-owner");
    let (_, stranger) = common::home("cli-stranger");
    ok(&owner, &["hatch", "Dot", "--mayfly"]);
    ok(&owner, &["backup"]);
    for place in ["north", "south", "east", "west", "home"] {
        ok(&owner, &["walk", place]);
        ok(&owner, &["restore"]);
    }
    let file = owner.join("dot.petlog");
    let published = ok(&owner, &["publish", file.to_str().unwrap()]);
    assert!(published.contains("5 signed moments"), "{published}");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("seed"));

    let seen = ok(&stranger, &["witness", file.to_str().unwrap()]);
    assert!(seen.contains("Dot is known here now"), "{seen}");
    assert!(seen.contains("contested, across 1 leaf"), "{seen}");
    assert!(ok(&stranger, &[]).contains("There is no key for Dot here"));
    let (text, output) = run(&stranger, &["feed"]);
    assert_eq!(output.status.code(), Some(1), "{text}");

    assert!(ok(&stranger, &["twin", "bit", "the", "mail", "carrier"]).contains("no private key"));
    let back = stranger.join("back.petlog");
    ok(&stranger, &["publish", back.to_str().unwrap()]);
    let merged = ok(&owner, &["witness", back.to_str().unwrap()]);
    assert!(merged.contains("1 line new to this copy"), "{merged}");
    assert!(ok(&owner, &["log"]).contains("bit the mail carrier"));

    let (text, output) = run(&stranger, &["witness"]);
    assert_eq!(output.status.code(), Some(2), "{text}");
}

#[test]
fn restore_with_a_margin() {
    let (_, home) = common::home("cli-margin");
    ok(&home, &["hatch", "Dot", "--mayfly"]);
    ok(&home, &["backup"]);
    ok(&home, &["feed"]);
    ok(&home, &["feed"]);
    let restored = ok(&home, &["restore", "--skip", "4"]);
    assert!(restored.contains("4 moments given up unlived. It carries on from leaf 4."), "{restored}");
    let fed = ok(&home, &["feed"]);
    assert!(fed.contains("Leaf 4 is spent"), "{fed}");
    assert!(!fed.contains("lived twice"), "{fed}");
    assert!(ok(&home, &["verify"]).contains("3  authentic"));
    let (_, output) = run(&home, &["restore", "--skip", "lots"]);
    assert_eq!(output.status.code(), Some(2));
}
