//! The public record, read the way an outsider reads it.
//!
//! Everything here is computed from `birth.pub` and `moments.log` alone. This is
//! the view of the pet that a verifier, a friend, or an evil twin has.

use crate::forge::Leak;
use crate::lms::{self, Hash, Signature};
use crate::pet::{Birth, Moment, Pet, Result};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::thread;

/// What a careful reader makes of one line of the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The signature verifies, and its leaf has signed nothing else.
    Authentic,
    /// The signature verifies, but its leaf has signed more than one thing. Any
    /// of them could be a forgery, and nothing in the record says which.
    Contested,
    /// The signature does not verify, or the line could not be read.
    Rejected,
}

pub struct Entry {
    pub moment: Moment,
    /// The leaf the signature claims. `None` if the line was unreadable.
    pub leaf: Option<u32>,
    pub verdict: Verdict,
    sig: Option<Signature>,
    hash: Hash,
}

impl Entry {
    pub fn signature(&self) -> Option<&Signature> {
        self.sig.as_ref()
    }

    pub fn is_valid(&self) -> bool {
        self.verdict != Verdict::Rejected
    }

    /// The first word of the deed: `fed`, `walked`, `cuddled`, or anything at all.
    pub fn verb(&self) -> &str {
        self.moment.deed.split(' ').next().unwrap_or("")
    }
}

pub struct Record {
    pub birth: Birth,
    /// In the order the world saw them.
    pub entries: Vec<Entry>,
    /// Valid entries by leaf.
    by_leaf: BTreeMap<u32, Vec<usize>>,
    /// What each contested leaf gives away, worked out on first use.
    leaks: OnceLock<Vec<(Leak, f64)>>,
}

impl Record {
    pub fn read(pet: &Pet) -> Result<Record> {
        Ok(Record::parse(pet.birth()?, &pet.moments_text()?))
    }

    pub fn parse(birth: Birth, text: &str) -> Record {
        let lines: Vec<&str> =
            text.lines().filter(|line| !line.trim().is_empty() && !line.starts_with('#')).collect();

        // Verification is a few thousand hashes per line, so spread it out.
        let workers = thread::available_parallelism().map_or(1, |n| n.get());
        let per_worker = lines.len().div_ceil(workers).max(1);
        let mut entries: Vec<Entry> = thread::scope(|scope| {
            let handles: Vec<_> = lines
                .chunks(per_worker)
                .map(|chunk| {
                    scope.spawn(|| chunk.iter().map(|line| read_line(&birth, line)).collect::<Vec<_>>())
                })
                .collect();
            handles.into_iter().flat_map(|h| h.join().expect("verifier panicked")).collect()
        });

        let mut by_leaf: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (index, entry) in entries.iter().enumerate() {
            if let (true, Some(leaf)) = (entry.is_valid(), entry.leaf) {
                by_leaf.entry(leaf).or_default().push(index);
            }
        }
        for indexes in by_leaf.values() {
            // The same line written down twice is a replay, not a second signature.
            let first = entries[indexes[0]].hash;
            if indexes.iter().any(|&i| entries[i].hash != first) {
                for &i in indexes {
                    entries[i].verdict = Verdict::Contested;
                }
            }
        }
        Record { birth, entries, by_leaf, leaks: OnceLock::new() }
    }

    /// One past the highest leaf the world has seen sign.
    pub fn frontier(&self) -> u32 {
        self.by_leaf.keys().next_back().map_or(0, |leaf| leaf + 1)
    }

    /// Has the world seen a valid signature from this leaf?
    pub fn witnessed(&self, leaf: u32) -> bool {
        self.by_leaf.contains_key(&leaf)
    }

    pub fn is_contested(&self, leaf: u32) -> bool {
        self.by_leaf.get(&leaf).is_some_and(|indexes| self.entries[indexes[0]].verdict == Verdict::Contested)
    }

    /// Leaves that have signed more than one thing, in order.
    pub fn contested(&self) -> Vec<u32> {
        self.by_leaf.keys().copied().filter(|&leaf| self.is_contested(leaf)).collect()
    }

    pub fn count(&self, verdict: Verdict) -> usize {
        self.entries.iter().filter(|e| e.verdict == verdict).count()
    }

    /// What the world's copies of a leaf's signatures give away.
    pub fn leak(&self, leaf: u32) -> Option<Leak> {
        let indexes = self.by_leaf.get(&leaf)?;
        let messages: Vec<Vec<u8>> = indexes.iter().map(|&i| self.entries[i].moment.message()).collect();
        let signed = indexes
            .iter()
            .zip(&messages)
            .filter_map(|(&i, message)| Some((message.as_slice(), self.entries[i].sig.as_ref()?)));
        Leak::gather(&self.birth.public, signed)
    }

    /// For every contested leaf, in order: what the record gives away about it, and
    /// the expected cost of forging from that, as a power of two.
    pub fn leaks(&self) -> &[(Leak, f64)] {
        self.leaks.get_or_init(|| {
            let contested = self.contested();
            let workers = thread::available_parallelism().map_or(1, |n| n.get());
            let per_worker = contested.len().div_ceil(workers).max(1);
            thread::scope(|scope| {
                let handles: Vec<_> = contested
                    .chunks(per_worker)
                    .map(|chunk| {
                        scope.spawn(move || {
                            let costed = |leaf: &u32| {
                                let leak = self.leak(*leaf)?;
                                let bits = leak.work_bits();
                                Some((leak, bits))
                            };
                            chunk.iter().filter_map(costed).collect::<Vec<_>>()
                        })
                    })
                    .collect();
                handles.into_iter().flat_map(|h| h.join().expect("costing panicked")).collect()
            })
        })
    }

    /// The contested leaf that is cheapest to forge from, with its cost in bits.
    pub fn weakest(&self) -> Option<&(Leak, f64)> {
        self.leaks().iter().min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// When a deed starting with `verb` last happened, according to the record.
    pub fn last(&self, verb: &str) -> Option<u64> {
        self.entries.iter().filter(|e| e.is_valid() && e.verb() == verb).map(|e| e.moment.time).max()
    }

    pub fn tally(&self, verb: &str) -> usize {
        self.entries.iter().filter(|e| e.is_valid() && e.verb() == verb).count()
    }

    /// The time of the last valid moment.
    pub fn last_time(&self) -> Option<u64> {
        self.entries.iter().filter(|e| e.is_valid()).map(|e| e.moment.time).max()
    }
}

fn read_line(birth: &Birth, line: &str) -> Entry {
    match Moment::from_line(line) {
        Some((moment, sig)) => {
            let message = moment.message();
            let verdict = match lms::verify(&birth.public, &message, &sig) {
                true => Verdict::Authentic,
                false => Verdict::Rejected,
            };
            let hash = lms::message_hash(&birth.public.id, sig.q, &sig.c, &message);
            Entry { moment, leaf: Some(sig.q), verdict, sig: Some(sig), hash }
        }
        None => {
            // Salvage what can be shown of a line that cannot be checked.
            let mut parts = line.split('\t');
            let time = parts.next().and_then(|t| t.parse().ok()).unwrap_or(0);
            let deed = parts.next().unwrap_or("(unreadable)").chars().take(60).collect();
            Entry {
                moment: Moment { time, deed },
                leaf: None,
                verdict: Verdict::Rejected,
                sig: None,
                hash: [0; 32],
            }
        }
    }
}
