//! The public record, away from the key: published, carried to another machine,
//! compared with other copies, and forged from.

mod common;

use common::{THEN, home, mayfly};
use mortal_pet::lms::{self, Lms};
use mortal_pet::mood::Life;
use mortal_pet::pet::{Error, Moment, Witnessed};
use mortal_pet::record::{Record, Verdict};
use std::fs;

#[test]
fn a_published_record_carries_no_secret_and_checks_out_elsewhere() {
    let pet = mayfly("publish");
    for n in 0..4 {
        pet.live("fed", THEN + n).unwrap();
    }
    let published = pet.published().unwrap();
    let key_text = fs::read_to_string(pet.key_path()).unwrap();
    let seed = key_text.lines().find_map(|line| line.strip_prefix("seed: ")).unwrap();
    assert!(!published.contains(seed));

    let (elsewhere, _) = home("publish-elsewhere");
    let (copy, outcome) = elsewhere.witness(&published, None).unwrap();
    assert_eq!(outcome, Witnessed { newcomer: true, added: 4, known: 0, skipped: 0 });
    assert_eq!(Life::of(copy.key().unwrap().as_ref()), Life::Gone);
    assert!(matches!(copy.live("fed", THEN + 9), Err(Error::Gone)));
    let record = Record::read(&copy).unwrap();
    assert_eq!(record.count(Verdict::Authentic), 4);
    assert_eq!(record.birth.public, pet.birth().unwrap().public);

    // Seeing the same record again adds nothing; seeing a longer one adds the rest.
    assert_eq!(elsewhere.witness(&published, None).unwrap().1.added, 0);
    pet.live("walked", THEN + 5).unwrap();
    let (_, outcome) = elsewhere.witness(&pet.published().unwrap(), None).unwrap();
    assert_eq!(outcome, Witnessed { newcomer: false, added: 1, known: 4, skipped: 0 });
}

#[test]
fn a_stranger_with_only_the_record_becomes_the_twin() {
    let pet = mayfly("stranger");
    pet.live("fed", THEN).unwrap();
    pet.backup(None).unwrap();
    for n in 0..5 {
        pet.live(&format!("walked {n}"), THEN + 1 + n).unwrap();
        pet.restore(None).unwrap();
    }

    // Another machine. No key was ever here.
    let (elsewhere, dir) = home("stranger-elsewhere");
    let (copy, _) = elsewhere.witness(&pet.published().unwrap(), None).unwrap();
    assert!(!dir.join("may").join("life.key").exists());
    let record = Record::read(&copy).unwrap();
    let (leak, _) = record.weakest().expect("the reuse is visible in the published record");
    let lie = Moment { time: THEN + 500, deed: "bit the mail carrier".into() };
    let (forged, _) = leak.grind(&lie.message(), 4, |_| true).unwrap();
    copy.witness(&lie, &forged).unwrap();

    // Back at the owner's, the stranger's copy of the record is taken at its word.
    let (home_again, outcome) = {
        let owner_home =
            mortal_pet::pet::Home::locate(Some(pet.dir().parent().unwrap().to_path_buf())).unwrap();
        owner_home.witness(&copy.published().unwrap(), None).unwrap()
    };
    assert_eq!(home_again, pet);
    assert_eq!((outcome.newcomer, outcome.added), (false, 1));
    let record = Record::read(&pet).unwrap();
    let last = record.entries.last().unwrap();
    assert_eq!(last.moment, lie);
    assert_eq!(last.verdict, Verdict::Contested);
    assert!(lms::verify(&record.birth.public, &lie.message(), last.signature().unwrap()));
}

#[test]
fn two_honest_looking_copies_disagree_when_compared() {
    // The same pet on two machines: the directory was copied, key and all.
    let pet = mayfly("two-machines");
    pet.live("fed", THEN).unwrap();
    let (other_home, other_dir) = home("two-machines-b");
    fs::create_dir_all(other_dir.join("may")).unwrap();
    for file in ["life.key", "birth.pub", "moments.log", "tree.cache"] {
        fs::copy(pet.dir().join(file), other_dir.join("may").join(file)).unwrap();
    }
    let clone = other_home.find("May").unwrap();

    pet.live("walked in the park", THEN + 10).unwrap();
    clone.live("cuddled on the couch", THEN + 11).unwrap();

    // Each record, on its own, is spotless.
    for copy in [&pet, &clone] {
        let record = Record::read(copy).unwrap();
        assert_eq!((record.count(Verdict::Authentic), record.contested().len()), (2, 0));
    }

    // Anyone who sees both knows leaf 1 signed twice.
    let (watcher, _) = home("two-machines-watcher");
    watcher.witness(&pet.published().unwrap(), None).unwrap();
    let (seen, outcome) = watcher.witness(&clone.published().unwrap(), None).unwrap();
    assert_eq!((outcome.added, outcome.known), (1, 1));
    let record = Record::read(&seen).unwrap();
    assert_eq!(record.contested(), [1]);
    assert_eq!(record.count(Verdict::Contested), 2);
}

#[test]
fn restoring_with_a_margin_makes_no_twin() {
    let pet = mayfly("margin");
    pet.live("fed", THEN).unwrap();
    pet.backup(None).unwrap();
    for n in 0..3 {
        pet.live("walked", THEN + 1 + n).unwrap();
    }
    let (_, next) = pet.restore_skipping(None, 5).unwrap();
    assert_eq!(next, 6, "the copy said 1; five are given up");
    let lived = pet.live("cuddled", THEN + 10).unwrap();
    assert_eq!(lived.leaf, 6);
    let record = Record::read(&pet).unwrap();
    assert!(record.contested().is_empty());
    assert_eq!(record.count(Verdict::Authentic), 5);

    // A margin smaller than what was lived is no margin.
    pet.restore_skipping(None, 2).unwrap();
    assert_eq!(pet.live("fed", THEN + 20).unwrap().leaf, 3);
    assert_eq!(Record::read(&pet).unwrap().contested(), [3]);

    // Skipping past the end spends the key.
    let (_, next) = pet.restore_skipping(None, 1000).unwrap();
    assert_eq!(next, 32);
    assert!(matches!(pet.live("fed", THEN + 30), Err(Error::Dead)));
    assert_eq!(pet.key().unwrap().unwrap().seed, None);
}

#[test]
fn records_that_are_not_records_are_turned_away() {
    let pet = mayfly("turned-away");
    pet.live("fed", THEN).unwrap();
    let published = pet.published().unwrap();
    let (elsewhere, dir) = home("turned-away-elsewhere");

    assert!(elsewhere.witness("", None).is_err());
    assert!(elsewhere.witness("hello\n---\nworld\n", None).is_err());
    for bad_name in ["../../escape", "a/b", "", "x\u{1b}[2J", &"n".repeat(40)] {
        let bent = published.replace("name: May", &format!("name: {bad_name}"));
        assert!(elsewhere.witness(&bent, None).is_err(), "accepted the name {bad_name:?}");
        assert!(elsewhere.witness(&published, Some(bad_name)).is_err(), "accepted --as {bad_name:?}");
    }
    assert!(
        !dir.exists() || fs::read_dir(&dir).unwrap().next().is_none(),
        "nothing should have been written"
    );
    assert!(!dir.parent().unwrap().join("escape").exists());

    // A different pet that happens to share a name does not get merged in.
    let (may, _) = elsewhere.witness(&published, None).unwrap();
    let impostor = home("turned-away-impostor").0.hatch("May", Lms::H5, THEN).unwrap();
    assert!(elsewhere.witness(&impostor.published().unwrap(), None).is_err());
    let (other, outcome) = elsewhere.witness(&impostor.published().unwrap(), Some("Other May")).unwrap();
    assert!(outcome.newcomer);
    assert_ne!(other, may);

    // Lines no moment could fill are left behind.
    let padded = format!("{published}{}\n", "f".repeat(10_000));
    assert_eq!(elsewhere.witness(&padded, None).unwrap().1.skipped, 1);
}

#[test]
fn a_torn_line_costs_one_moment_not_two() {
    let pet = mayfly("torn");
    pet.live("fed", THEN).unwrap();
    pet.live("walked", THEN + 1).unwrap();
    // Power fails partway through writing the second line.
    let path = pet.moments_path();
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, &text[..text.len() - 700]).unwrap();

    pet.live("cuddled", THEN + 2).unwrap();
    let record = Record::read(&pet).unwrap();
    let verdicts: Vec<Verdict> = record.entries.iter().map(|e| e.verdict).collect();
    assert_eq!(verdicts, [Verdict::Authentic, Verdict::Rejected, Verdict::Authentic]);
}

#[test]
fn leftovers_from_a_dead_process_are_swept_up() {
    let pet = mayfly("leftovers");
    let stale = pet.dir().join("life.key.tmp99999");
    fs::write(&stale, "half a key").unwrap();
    let innocent = pet.dir().join("notes.tmpl");
    fs::write(&innocent, "mine").unwrap();
    pet.live("fed", THEN).unwrap();
    assert!(!stale.exists());
    assert!(innocent.exists());
}
