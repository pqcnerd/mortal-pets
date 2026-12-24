//! How the pet is doing, worked out from its key and its public record.
//!
//! None of this is stored anywhere. Hunger is how long ago the record last says
//! `fed`. That keeps the amount of state at exactly one counter, and it means a
//! forged record changes how the pet appears to be doing, which is what forgery
//! is for.

use crate::pet::Key;
use crate::record::Record;

/// Whether there is any life left in the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Life {
    Alive {
        spent: u32,
        left: u32,
    },
    /// Every leaf is spent.
    Dead,
    /// There is no key file here: it was lost, or this is somebody else's pet,
    /// known only by its public record.
    Gone,
}

impl Life {
    pub fn of(key: Option<&Key>) -> Life {
        match key {
            None => Life::Gone,
            Some(key) if key.left() == 0 => Life::Dead,
            Some(key) => Life::Alive { spent: key.next, left: key.left() },
        }
    }

    pub fn is_alive(self) -> bool {
        matches!(self, Life::Alive { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Hatchling,
    Grown,
    Elder,
}

impl Stage {
    pub fn of(spent: u32, total: u32) -> Stage {
        match spent as u64 * 8 / total.max(1) as u64 {
            0 => Stage::Hatchling,
            1..=5 => Stage::Grown,
            _ => Stage::Elder,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Stage::Hatchling => "hatchling",
            Stage::Grown => "grown",
            Stage::Elder => "elder",
        }
    }
}

/// The three things a pet wants, each named by the deed that answers it.
pub const NEEDS: [Need; 3] = [
    Need { verb: "fed", lacking: "hungry" },
    Need { verb: "walked", lacking: "restless" },
    Need { verb: "cuddled", lacking: "lonely" },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Need {
    pub verb: &'static str,
    pub lacking: &'static str,
}

pub const FULL: u8 = 5;

/// How satisfied a need is, 0 to [`FULL`], given the seconds since it was last met.
pub fn level(since: u64) -> u8 {
    match since / 3600 {
        0..3 => 5,
        3..8 => 4,
        8..16 => 3,
        16..30 => 2,
        30..72 => 1,
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Happy,
    Fine,
    /// Something is running low.
    Wanting(Need),
    /// Everything ran out a while ago.
    Forlorn,
}

pub struct Wellbeing {
    /// For each of [`NEEDS`]: when it was last met, if ever, and its level now.
    pub needs: [(Need, Option<u64>, u8); 3],
    pub mood: Mood,
}

impl Wellbeing {
    pub fn of(record: &Record, now: u64) -> Wellbeing {
        let needs = NEEDS.map(|need| {
            let last = record.last(need.verb);
            // A pet that has never been fed has been hungry since it was born.
            let since = now.saturating_sub(last.unwrap_or(record.birth.born));
            (need, last, level(since))
        });
        let lowest = needs.iter().min_by_key(|n| n.2).unwrap();
        let mood = match lowest.2 {
            4.. => Mood::Happy,
            2..4 => Mood::Fine,
            _ if needs.iter().all(|n| n.2 == 0) => Mood::Forlorn,
            _ => Mood::Wanting(lowest.0),
        };
        Wellbeing { needs, mood }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_follow_the_fraction_of_life_spent() {
        assert_eq!(Stage::of(0, 1024), Stage::Hatchling);
        assert_eq!(Stage::of(127, 1024), Stage::Hatchling);
        assert_eq!(Stage::of(128, 1024), Stage::Grown);
        assert_eq!(Stage::of(767, 1024), Stage::Grown);
        assert_eq!(Stage::of(768, 1024), Stage::Elder);
        assert_eq!(Stage::of(31, 32), Stage::Elder);
    }

    #[test]
    fn needs_run_down_over_three_days() {
        let hours = |h: u64| level(h * 3600);
        assert_eq!([hours(0), hours(3), hours(8), hours(16), hours(30), hours(72)], [5, 4, 3, 2, 1, 0]);
    }
}
