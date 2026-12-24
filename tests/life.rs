//! A pet's life, from the outside: what the files on disk let happen.

mod common;

use common::{THEN, home, mayfly};
use mortal_pet::lms::{self, Lms};
use mortal_pet::mood::{Life, Mood, Wellbeing};
use mortal_pet::pet::{Error, Key, Moment};
use mortal_pet::record::{Record, Verdict};
use mortal_pet::render::View;
use std::collections::HashSet;
use std::fs;

#[test]
fn a_whole_life() {
    let pet = mayfly("whole-life");
    let birth = pet.birth().unwrap();
    assert_eq!(birth.total(), 32);

    for n in 0..32u32 {
        let deed = ["fed", "walked", "cuddled"][n as usize % 3];
        let lived = pet.live(deed, THEN + n as u64).unwrap();
        assert_eq!((lived.leaf, lived.left), (n, 31 - n));
    }

    // The 33rd moment has nothing to be signed with.
    assert!(matches!(pet.live("fed", THEN + 99), Err(Error::Dead)));

    // The seed is erased with the last leaf, so editing `next` back cannot revive it.
    let key = pet.key().unwrap().unwrap();
    assert_eq!((key.next, key.seed, key.left()), (32, None, 0));
    assert_eq!(Life::of(Some(&key)), Life::Dead);
    let text = fs::read_to_string(pet.key_path()).unwrap();
    fs::write(pet.key_path(), text.replace("next: 32", "next: 3")).unwrap();
    assert!(matches!(pet.live("fed", THEN + 100), Err(Error::Dead)));

    let record = Record::read(&pet).unwrap();
    assert_eq!(record.entries.len(), 32);
    assert_eq!(record.count(Verdict::Authentic), 32);
    assert!(record.contested().is_empty());
    assert_eq!(record.frontier(), 32);
    assert_eq!((record.tally("fed"), record.tally("walked"), record.tally("cuddled")), (11, 11, 10));
    let leaves: HashSet<u32> = record.entries.iter().filter_map(|e| e.leaf).collect();
    assert_eq!(leaves.len(), 32);
}

#[test]
fn every_moment_is_a_plain_lms_signature() {
    let pet = mayfly("plain-lms");
    pet.live("fed strawberries", THEN).unwrap();
    let public = pet.birth().unwrap().public;
    let text = fs::read_to_string(pet.moments_path()).unwrap();
    let line = text.lines().find(|line| !line.starts_with('#')).unwrap();
    let (moment, sig) = Moment::from_line(line).unwrap();
    assert_eq!(moment, Moment { time: THEN, deed: "fed strawberries".into() });
    assert_eq!(moment.message(), format!("mortal-pet/1\n{THEN}\nfed strawberries").into_bytes());
    assert!(lms::verify(&public, &moment.message(), &sig));
}

#[test]
fn an_edited_record_is_rejected() {
    let pet = mayfly("edited-record");
    pet.live("fed kibble", THEN).unwrap();
    pet.live("walked", THEN + 1).unwrap();
    let path = pet.moments_path();
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replace("fed kibble", "fed caviar") + "not a moment at all\n").unwrap();

    let record = Record::read(&pet).unwrap();
    let verdicts: Vec<Verdict> = record.entries.iter().map(|e| e.verdict).collect();
    assert_eq!(verdicts, [Verdict::Rejected, Verdict::Authentic, Verdict::Rejected]);
    // Without a reused leaf there is nothing to forge from.
    assert!(record.weakest().is_none());
    assert_eq!(record.tally("fed"), 0);
}

#[test]
fn restoring_a_backup_makes_a_twin() {
    let pet = mayfly("twin");
    let public = pet.birth().unwrap().public;
    pet.live("fed", THEN).unwrap();
    let (backup, at) = pet.backup(None).unwrap();
    assert_eq!(at, 1);

    // Live a moment, go back, live it differently. Several times over, because
    // the test should not take the minutes a single reuse would.
    for n in 0..5 {
        let lived = pet.live(&format!("walked route {n}"), THEN + 10 + n).unwrap();
        assert_eq!(lived.leaf, 1, "the restored key hands out leaf 1 again");
        let (from, next) = pet.restore(None).unwrap();
        assert_eq!((from, next), (backup.clone(), 1));
    }

    let key = pet.key().unwrap();
    let record = Record::read(&pet).unwrap();
    let view = View { record: &record, key: key.as_ref(), now: THEN + 60 };
    assert_eq!(view.forgotten(), 1, "the key says one moment, the world saw two leaves");
    assert_eq!(record.contested(), [1]);
    assert_eq!(record.count(Verdict::Contested), 5);
    assert_eq!(record.count(Verdict::Authentic), 1);

    // The twin: public key and public record in, signature out.
    let (leak, bits) = record.weakest().unwrap();
    assert_eq!((leak.leaf(), leak.signatures()), (1, 5));
    assert!(*bits < 24.0, "five signatures should make this cheap, not 2^{bits}");
    let lie = Moment { time: THEN + 3600, deed: "bit the mail carrier".into() };
    let (forged, _) = leak.grind(&lie.message(), 4, |_| true).unwrap();
    assert!(lms::verify(&public, &lie.message(), &forged));
    pet.witness(&lie, &forged).unwrap();

    // The record now holds a moment the pet never lived, indistinguishable from the rest.
    let record = Record::read(&pet).unwrap();
    let last = record.entries.last().unwrap();
    assert_eq!(
        (last.moment.deed.as_str(), last.verdict, last.leaf),
        ("bit the mail carrier", Verdict::Contested, Some(1))
    );
    assert_eq!(record.count(Verdict::Rejected), 0);

    // Leaves that signed once are as sound as ever.
    assert_eq!(record.entries[0].verdict, Verdict::Authentic);
    assert!(record.leak(0).unwrap().work_bits() > 255.0);
}

#[test]
fn reliving_a_moment_identically_gives_nothing_away() {
    let pet = mayfly("replay");
    pet.backup(None).unwrap();
    pet.live("cuddled", THEN).unwrap();
    pet.restore(None).unwrap();
    pet.live("cuddled", THEN).unwrap();

    let record = Record::read(&pet).unwrap();
    assert_eq!(record.entries.len(), 2);
    assert_eq!(record.count(Verdict::Authentic), 2);
    assert!(record.contested().is_empty());
}

#[test]
fn skipping_ahead_loses_moments_and_nothing_else() {
    let pet = mayfly("skip-ahead");
    pet.live("fed", THEN).unwrap();
    pet.backup(None).unwrap();
    pet.live("walked", THEN + 1).unwrap();
    pet.live("cuddled", THEN + 2).unwrap();
    pet.restore(None).unwrap();

    // The safe way to come back from a backup: move `next` past anything the
    // key might have signed since. Here, generously, to 10.
    let text = fs::read_to_string(pet.key_path()).unwrap();
    assert!(text.contains("next: 1\n"));
    fs::write(pet.key_path(), text.replace("next: 1\n", "next: 10\n")).unwrap();

    let lived = pet.live("fed", THEN + 3).unwrap();
    assert_eq!((lived.leaf, lived.left), (10, 21));
    let key = pet.key().unwrap();
    let record = Record::read(&pet).unwrap();
    let view = View { record: &record, key: key.as_ref(), now: THEN + 4 };
    assert!(record.contested().is_empty());
    assert_eq!(view.lost(), 7, "leaves 3 to 9 were spent on nothing");
    assert_eq!(view.forgotten(), 0);
}

#[test]
fn a_damaged_tree_cache_is_regrown() {
    let pet = mayfly("damaged-cache");
    let cache = pet.dir().join("tree.cache");
    pet.live("fed", THEN).unwrap();

    // Truncated: wrong size, regrown before signing.
    fs::write(&cache, b"junk").unwrap();
    pet.live("fed", THEN + 1).unwrap();

    // Right size, right root, one bad node below it: caught by checking the
    // signature before letting it out.
    let mut bytes = fs::read(&cache).unwrap();
    for byte in &mut bytes[32..] {
        *byte ^= 0xff;
    }
    fs::write(&cache, &bytes).unwrap();
    pet.live("fed", THEN + 2).unwrap();

    fs::remove_file(&cache).unwrap();
    pet.live("fed", THEN + 3).unwrap();

    let record = Record::read(&pet).unwrap();
    assert_eq!(record.count(Verdict::Authentic), 4);
    assert_eq!(pet.key().unwrap().unwrap().next, 4);
}

#[test]
fn another_pets_key_is_refused() {
    let (home, _) = home("wrong-key");
    let a = home.hatch("Ada", Lms::H5, THEN).unwrap();
    let b = home.hatch("Bo", Lms::H5, THEN).unwrap();
    let (a_backup, _) = a.backup(None).unwrap();
    assert!(b.restore(Some(&a_backup)).is_err());
    assert!(home.hatch("Ada", Lms::H5, THEN).is_err(), "names are not reused");

    // Copied in by hand, it is refused at the point of use, before any leaf is spent.
    fs::copy(a.key_path(), b.key_path()).unwrap();
    assert!(b.live("fed", THEN).is_err());
    assert_eq!(Key::from_text(&fs::read_to_string(b.key_path()).unwrap()).unwrap().next, 0);
}

#[test]
fn a_missing_key_leaves_the_record() {
    let pet = mayfly("missing-key");
    pet.live("fed", THEN).unwrap();
    fs::remove_file(pet.key_path()).unwrap();
    assert!(matches!(pet.live("fed", THEN + 1), Err(Error::Gone)));
    assert_eq!(Life::of(pet.key().unwrap().as_ref()), Life::Gone);
    assert_eq!(Record::read(&pet).unwrap().count(Verdict::Authentic), 1);
}

#[test]
fn simultaneous_care_never_shares_a_leaf() {
    let pet = mayfly("simultaneous");
    std::thread::scope(|scope| {
        for worker in 0..8u64 {
            let pet = pet.clone();
            scope.spawn(move || {
                for n in 0..4u64 {
                    pet.live(&format!("cuddled by {worker}"), THEN + worker * 10 + n).unwrap();
                }
            });
        }
    });
    let record = Record::read(&pet).unwrap();
    assert_eq!(record.count(Verdict::Authentic), 32);
    assert!(record.contested().is_empty());
    assert_eq!(pet.key().unwrap().unwrap().left(), 0);
}

#[test]
fn wellbeing_follows_the_record() {
    let pet = mayfly("wellbeing");
    let hour = 3600;
    let at = |now| Wellbeing::of(&Record::read(&pet).unwrap(), now).mood;

    assert_eq!(at(THEN), Mood::Happy, "newly hatched");
    assert!(matches!(at(THEN + 40 * hour), Mood::Wanting(_)));
    assert_eq!(at(THEN + 100 * hour), Mood::Forlorn);

    pet.live("fed", THEN + 100 * hour).unwrap();
    pet.live("walked", THEN + 100 * hour).unwrap();
    match at(THEN + 100 * hour) {
        Mood::Wanting(need) => assert_eq!(need.lacking, "lonely"),
        other => panic!("expected lonely, got {other:?}"),
    }
    pet.live("cuddled", THEN + 100 * hour).unwrap();
    assert_eq!(at(THEN + 100 * hour), Mood::Happy);

    // Neglect costs moods, never moments.
    assert_eq!(pet.key().unwrap().unwrap().left(), 29);
    assert_eq!(at(THEN + 1000 * hour), Mood::Forlorn);
    assert_eq!(pet.key().unwrap().unwrap().left(), 29);
}
