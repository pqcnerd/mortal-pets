//! The record is public, so it is input from strangers. Whatever is done to it,
//! reading it must not crash, and must not turn up a moment the key never signed.

mod common;

use common::{THEN, mayfly};
use mortal_pet::record::Record;
use mortal_pet::render::{self, Paint, View};
use std::collections::HashSet;

/// xorshift64: enough randomness to be thorough, and the same every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

#[test]
fn a_mangled_record_never_yields_a_new_moment() {
    let pet = mayfly("mangled");
    pet.live("fed strawberries", THEN).unwrap();
    pet.backup(None).unwrap();
    pet.live("walked by the river", THEN + 1).unwrap();
    pet.restore(None).unwrap();
    pet.live("cuddled", THEN + 2).unwrap();
    pet.live("fed", THEN + 3).unwrap();

    let birth = pet.birth().unwrap();
    let original = pet.moments_text().unwrap();
    let signed: HashSet<(u64, String, Option<u32>)> = Record::parse(birth.clone(), &original)
        .entries
        .iter()
        .map(|e| (e.moment.time, e.moment.deed.clone(), e.leaf))
        .collect();
    assert_eq!(signed.len(), 4);

    let mut rng = Rng(0x6d6f7274616c);
    let plain = Paint { on: false };
    for round in 0..1500 {
        let mut bytes = original.clone().into_bytes();
        for _ in 0..1 + rng.below(3) {
            let at = rng.below(bytes.len());
            match rng.below(6) {
                0 => bytes[at] ^= 1 << rng.below(8),
                1 => bytes[at] = rng.next() as u8,
                2 => drop(bytes.drain(at..(at + rng.below(200)).min(bytes.len()))),
                3 => bytes.insert(at, [b'\t', b'\n', 0x1b, 0xff, b'0'][rng.below(5)]),
                4 => bytes.truncate(at),
                _ => {
                    let from = rng.below(bytes.len());
                    let piece: Vec<u8> = bytes[from..(from + rng.below(4000)).min(bytes.len())].to_vec();
                    bytes.splice(at..at, piece);
                }
            }
        }
        let text = String::from_utf8_lossy(&bytes);
        let record = Record::parse(birth.clone(), &text);
        for entry in record.entries.iter().filter(|e| e.is_valid()) {
            let key = (entry.moment.time, entry.moment.deed.clone(), entry.leaf);
            assert!(signed.contains(&key), "round {round}: {key:?} was never signed");
        }
        // Whatever it says, it can be put on screen.
        let key = pet.key().unwrap();
        let view = View { record: &record, key: key.as_ref(), now: THEN + 60 };
        let screen = render::status(&view, plain, false) + &render::log(&record, None, plain);
        assert!(!screen.contains('\x1b'), "round {round}: an escape reached the screen");
    }
}

#[test]
fn absurd_but_well_formed_lines_are_survivable() {
    let pet = mayfly("absurd");
    pet.live("fed", THEN).unwrap();
    let birth = pet.birth().unwrap();
    let line = pet.moments_text().unwrap().lines().last().unwrap().to_string();
    let sig = line.rsplit('\t').next().unwrap();

    let text = [
        format!("{}\tfed\t{sig}", u64::MAX),
        format!("0\t{}\t{sig}", "long ".repeat(10_000)),
        format!("{THEN}\t\x1b]0;owned\x07\u{202e}fed\t{sig}"),
        format!("{THEN}\tfed\t{}", "00".repeat(100_000)),
        "\t\tfed\t\t".to_string(),
        "18446744073709551616\tfed\tzz".to_string(),
    ]
    .join("\n");
    let record = Record::parse(birth, &text);
    assert_eq!(record.entries.len(), 6);
    assert!(record.entries.iter().all(|e| !e.is_valid()));
    let screen = render::log(&record, None, Paint { on: false });
    assert!(!screen.contains('\x1b') && !screen.contains('\x07') && !screen.contains('\u{202e}'));
    assert!(screen.lines().all(|line| line.chars().count() < 400), "a line ran away");
}
