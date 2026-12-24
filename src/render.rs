//! Everything that ends up on a terminal.

use crate::lms::Id;
use crate::mood::{FULL, Life, Mood, Stage, Wellbeing};
use crate::pet::Key;
use crate::record::{Entry, Record, Verdict};

/// ANSI colour, or not.
#[derive(Clone, Copy)]
pub struct Paint {
    pub on: bool,
}

impl Paint {
    /// Colour if stdout is a terminal, unless `NO_COLOR` says otherwise.
    /// `FORCE_COLOR` turns it on regardless.
    pub fn detect() -> Paint {
        use std::io::IsTerminal;
        let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
        Paint { on: set("FORCE_COLOR") || (std::io::stdout().is_terminal() && !set("NO_COLOR")) }
    }

    fn wrap(self, codes: &str, text: &str) -> String {
        match self.on {
            true => format!("\x1b[{codes}m{text}\x1b[0m"),
            false => text.to_string(),
        }
    }

    pub fn fg(self, colour: u8, text: &str) -> String {
        self.wrap(&format!("38;5;{colour}"), text)
    }

    pub fn bold(self, text: &str) -> String {
        self.wrap("1", text)
    }

    pub fn dim(self, text: &str) -> String {
        self.wrap("2", text)
    }

    pub fn red(self, text: &str) -> String {
        self.fg(RED, text)
    }
}

const RED: u8 = 196;
const UNLIVED: u8 = 238;
const LOST: u8 = 94;
const NEXT: u8 = 231;

/// A pet's appearance, drawn from its key identifier. Same key, same face.
#[derive(Clone, Copy)]
pub struct Look {
    ears: usize,
    cheek: usize,
    feet: usize,
    pub tint: u8,
}

impl Look {
    pub fn of(id: &Id) -> Look {
        const TINTS: [u8; 6] = [215, 117, 150, 183, 222, 210];
        Look {
            ears: id[0] as usize % 4,
            cheek: id[1] as usize % 4,
            feet: id[2] as usize % 4,
            tint: TINTS[id[3] as usize % TINTS.len()],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Happy,
    Fine,
    Wanting,
    Forlorn,
    /// Restored from a backup, and missing some of what the world remembers.
    Confused,
    /// Not the pet.
    Twin,
}

pub const ART_WIDTH: usize = 9;
pub const ART_HEIGHT: usize = 5;

/// The pet, as [`ART_HEIGHT`] lines of [`ART_WIDTH`] columns.
pub fn creature(look: Look, stage: Stage, face: Face, blink: bool) -> Vec<String> {
    let (mut left, mut right) = match face {
        Face::Happy => ('^', '^'),
        Face::Forlorn => (';', ';'),
        Face::Confused => ('o', 'O'),
        Face::Twin => ('@', '@'),
        Face::Fine | Face::Wanting if stage == Stage::Elder => ('u', 'u'),
        Face::Fine | Face::Wanting => ('o', 'o'),
    };
    if blink {
        (left, right) = ('-', '-');
    }
    let mouth = match face {
        Face::Happy => 'w',
        Face::Fine => 'v',
        Face::Wanting => '~',
        Face::Forlorn => 'n',
        Face::Confused => 'o',
        Face::Twin => 'W',
    };
    let cheek = [' ', '=', '*', ':'][look.cheek];
    match stage {
        Stage::Hatchling => vec![
            " ".repeat(ART_WIDTH),
            " ".repeat(ART_WIDTH),
            ["  /\\_/\\  ", "  (\\_/)  ", "  n___n  ", "  \\\\_//  "][look.ears].to_string(),
            format!(" ( {left}{mouth}{right} ) "),
            "  `---'  ".to_string(),
        ],
        Stage::Grown | Stage::Elder => vec![
            [" /\\___/\\ ", " (\\___/) ", " n_____n ", " \\\\___// "][look.ears].to_string(),
            format!("(  {left} {right}  )"),
            format!("( {cheek} {mouth} {cheek} )"),
            " \\_____/ ".to_string(),
            ["  U   U  ", "  \"   \"  ", "  d   b  ", "  v   v  "][look.feet].to_string(),
        ],
    }
}

fn grave() -> Vec<String> {
    ["   ___   ", "  /   \\  ", " | RIP | ", " |     | ", "_|_____|_"].map(String::from).to_vec()
}

/// A pet, its key (if it still has one), its record, and the time.
pub struct View<'a> {
    pub record: &'a Record,
    pub key: Option<&'a Key>,
    pub now: u64,
}

impl View<'_> {
    pub fn life(&self) -> Life {
        Life::of(self.key)
    }

    fn name(&self) -> &str {
        &self.record.birth.name
    }

    fn total(&self) -> u32 {
        self.record.birth.total()
    }

    /// Leaves the key regards as spent.
    fn spent(&self) -> u32 {
        match self.life() {
            Life::Alive { spent, .. } => spent,
            Life::Dead => self.total(),
            Life::Gone => self.record.frontier(),
        }
    }

    /// Moments the world remembers that the key does not.
    pub fn forgotten(&self) -> u32 {
        match self.life() {
            Life::Alive { spent, .. } => self.record.frontier().saturating_sub(spent),
            _ => 0,
        }
    }

    /// Leaves the key has spent that the world never saw sign anything.
    pub fn lost(&self) -> u32 {
        (0..self.spent()).filter(|&leaf| !self.record.witnessed(leaf)).count() as u32
    }

    fn face(&self, wellbeing: &Wellbeing) -> Face {
        if self.forgotten() > 0 {
            return Face::Confused;
        }
        match wellbeing.mood {
            Mood::Happy => Face::Happy,
            Mood::Fine => Face::Fine,
            Mood::Wanting(_) => Face::Wanting,
            Mood::Forlorn => Face::Forlorn,
        }
    }
}

/// The main screen.
pub fn status(view: &View, paint: Paint, blink: bool) -> String {
    status_sized(view, paint, blink, true)
}

/// The main screen, with or without the map of leaves.
pub fn status_sized(view: &View, paint: Paint, blink: bool, map: bool) -> String {
    let record = view.record;
    let look = Look::of(&record.birth.public.id);
    let wellbeing = Wellbeing::of(record, view.now);
    let life = view.life();
    let total = view.total();
    let contested = record.contested();

    let art: Vec<String> = match life {
        Life::Alive { spent, .. } => creature(look, Stage::of(spent, total), view.face(&wellbeing), blink)
            .iter()
            .map(|line| paint.fg(look.tint, line))
            .collect(),
        Life::Dead => grave().iter().map(|line| paint.dim(line)).collect(),
        Life::Gone => {
            // No key here, but the face comes from the public key and the mood
            // from the record, so the pet can be drawn as the world sees it.
            let stage = Stage::of(view.spent().min(total - 1), total);
            creature(look, stage, view.face(&wellbeing), false).iter().map(|line| paint.dim(line)).collect()
        }
    };
    // Same key, same face. The twin shows up the moment a leaf has signed twice.
    let twin: Vec<String> = match contested.is_empty() {
        true => vec![String::new(); ART_HEIGHT],
        false => {
            let stage = Stage::of(view.spent().min(total - 1), total);
            creature(look, stage, Face::Twin, false)
                .iter()
                .map(|line| format!("  {}", paint.red(line)))
                .collect()
        }
    };

    let born = date(record.birth.born);
    let key_id = &crate::hex::encode(&record.birth.public.id)[..8];
    let headline = match life {
        Life::Alive { spent, .. } => {
            format!("{} · born {born} · key {key_id}", Stage::of(spent, total).name())
        }
        Life::Dead => {
            let died = record.last_time().map_or_else(|| "?".to_string(), date);
            format!("{born} to {died} · key {key_id}")
        }
        Life::Gone => format!("no key here · born {born} · key {key_id}"),
    };
    let count = match life {
        Life::Alive { spent, left } => format!(
            "{} of {} moments lived · {} left",
            grouped(spent),
            grouped(total),
            paint.bold(&grouped(left))
        ),
        Life::Dead => format!("{} of {} moments lived", grouped(total), grouped(total)),
        Life::Gone => format!("{} moments on record", grouped(record.entries.len() as u32)),
    };
    let info = [String::new(), paint.bold(view.name()), paint.dim(&headline), String::new(), count];

    let mut out = String::from("\n");
    for row in 0..ART_HEIGHT {
        out += &format!("  {}{}   {}\n", art[row], twin[row], info[row]);
    }
    out.push('\n');

    if life.is_alive() {
        for (need, last, level) in wellbeing.needs {
            let dots = "●".repeat(level as usize) + &"○".repeat((FULL - level) as usize);
            let when = last.map_or_else(|| "not yet".to_string(), |t| ago(view.now, t));
            out += &format!("  {:<8} {}  {}\n", need.verb, paint.fg(look.tint, &dots), paint.dim(&when));
        }
        out.push('\n');
    }

    if map {
        out += &life_map(view, look, paint);
        out.push('\n');
    }
    for line in narration(view, &wellbeing, &contested) {
        out += &format!("  {line}\n");
    }
    out
}

/// What the narrator has to say, most pressing first.
fn narration(view: &View, wellbeing: &Wellbeing, contested: &[u32]) -> Vec<String> {
    let name = view.name();
    let record = view.record;
    let mut lines = Vec::new();

    match view.life() {
        Life::Dead => {
            let times = |verb: &str| plural(record.tally(verb) as u32, "time");
            lines.push(format!(
                "{name} was fed {}, walked {} and cuddled {}.",
                times("fed"),
                times("walked"),
                times("cuddled"),
            ));
            lines.push("The key is spent. Nothing more can be signed in its name.".to_string());
        }
        Life::Gone => {
            lines.push(format!("There is no key for {name} here, so nothing new can be signed."));
            lines.push("Everything in its record can still be read and checked.".to_string());
        }
        Life::Alive { left, .. } => {
            let forgotten = view.forgotten();
            if forgotten > 0 {
                let which = match forgotten {
                    1 => "moment".to_string(),
                    n => plural(n, "moment"),
                };
                lines.push(format!("{name} does not remember its last {which}. The world does."));
            } else if left <= 8 {
                lines.push(format!("{name} has {} left.", plural(left, "moment")));
            } else {
                lines.push(match wellbeing.mood {
                    Mood::Happy => format!("{name} is happy."),
                    Mood::Fine => format!("{name} is fine."),
                    Mood::Wanting(need) => format!("{name} is {}.", need.lacking),
                    Mood::Forlorn => {
                        let alone = view.now.saturating_sub(record.last_time().unwrap_or(record.birth.born));
                        format!("{name} has been waiting {}. Waiting costs it nothing.", span(alone))
                    }
                });
            }
        }
    }

    let lost = view.lost();
    if lost > 0 {
        lines.push(format!(
            "{} spent with nothing to show: the key moved on, and no signature was ever seen.",
            capitalised(&plural(lost, "moment"))
        ));
    }

    if !contested.is_empty() {
        let count = contested.len() as u32;
        let (was, those) = if count == 1 { ("was", "that moment") } else { ("were", "those moments") };
        lines.push(String::new());
        lines.push(format!("{} {was} lived twice.", capitalised(&plural(count, "moment"))));
        let cost =
            record.weakest().map_or(String::new(), |(_, bits)| format!(", for about 2^{bits:.0} hashes"));
        lines.push(format!("Anyone holding the public record can now sign as {name} in {those}{cost}."));
    }
    lines
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cell {
    Unlived,
    Lived,
    /// Spent by the key, but the world never saw a signature.
    Lost,
    /// Signed more than once.
    Twice,
    /// The leaf the key will spend next.
    Next,
}

impl Cell {
    fn colour(self, look: Look) -> u8 {
        match self {
            Cell::Unlived => UNLIVED,
            Cell::Lived => look.tint,
            Cell::Lost => LOST,
            Cell::Twice => RED,
            Cell::Next => NEXT,
        }
    }

    fn glyph(self) -> char {
        match self {
            Cell::Unlived => '.',
            Cell::Lived => '#',
            Cell::Lost => '-',
            Cell::Twice => 'X',
            Cell::Next => '>',
        }
    }

    fn label(self) -> &'static str {
        match self {
            Cell::Unlived => "left",
            Cell::Lived => "lived",
            Cell::Lost => "lost",
            Cell::Twice => "lived twice",
            Cell::Next => "next",
        }
    }
}

/// Every leaf of the tree, one cell each: a whole life at a glance.
fn life_map(view: &View, look: Look, paint: Paint) -> String {
    let total = view.total() as usize;
    if total > 1024 {
        return String::new();
    }
    let spent = view.spent();
    let alive = view.life().is_alive();
    let cells: Vec<Cell> = (0..total as u32)
        .map(|leaf| {
            if view.record.is_contested(leaf) {
                Cell::Twice
            } else if alive && leaf == spent {
                Cell::Next
            } else if view.record.witnessed(leaf) {
                Cell::Lived
            } else if leaf < spent {
                Cell::Lost
            } else {
                Cell::Unlived
            }
        })
        .collect();
    let columns = total.min(64);
    let rows: Vec<&[Cell]> = cells.chunks(columns).collect();

    let mut out = String::new();
    if paint.on {
        // Two rows of leaves per line of text: the upper half-block takes the
        // foreground colour, the lower half shows the background.
        for pair in rows.chunks(2) {
            out += "  ";
            let mut current = None;
            for column in 0..columns {
                let top = pair[0][column].colour(look);
                let bottom = pair.get(1).map_or(top, |row| row[column].colour(look));
                if current != Some((top, bottom)) {
                    out += &format!("\x1b[38;5;{top};48;5;{bottom}m");
                    current = Some((top, bottom));
                }
                out.push('▀');
            }
            out += "\x1b[0m\n";
        }
    } else {
        for row in &rows {
            out += "  ";
            out.extend(row.iter().map(|cell| cell.glyph()));
            out.push('\n');
        }
    }

    let legend: Vec<String> = [Cell::Lived, Cell::Next, Cell::Unlived, Cell::Lost, Cell::Twice]
        .into_iter()
        .filter(|kind| cells.contains(kind))
        .map(|kind| match paint.on {
            true => format!("{} {}", paint.fg(kind.colour(look), "■"), paint.dim(kind.label())),
            false => format!("{} {}", kind.glyph(), kind.label()),
        })
        .collect();
    out += &format!("  {}\n", legend.join("   "));
    out
}

/// The record as a table: entry number, leaf, time, deed, verdict.
pub fn log(record: &Record, last: Option<usize>, paint: Paint) -> String {
    if record.entries.is_empty() {
        return "  The record is empty.\n".to_string();
    }
    let skip = last.map_or(0, |n| record.entries.len().saturating_sub(n));
    let shown = || record.entries.iter().enumerate().skip(skip);
    let width = deed_width(shown().map(|(_, entry)| entry));
    let mut out = String::new();
    if skip > 0 {
        out += &paint.dim(&format!("  ({} earlier; --all shows them)\n", plural(skip as u32, "entry")));
    }
    out += &log_header(paint);
    for (index, entry) in shown() {
        out += &log_line(index + 1, entry, width, paint);
    }
    out
}

pub fn log_header(paint: Paint) -> String {
    paint.dim(&format!("  {:>5}  {:>5}  {:<16}  {}\n", "entry", "leaf", "when (UTC)", "deed"))
}

/// How wide the deed column must be for the verdicts after it to line up.
pub fn deed_width<'a>(entries: impl Iterator<Item = &'a Entry>) -> usize {
    entries.map(|entry| shown(&entry.moment.deed).chars().count()).max().unwrap_or(0).min(48)
}

pub fn log_line(number: usize, entry: &Entry, width: usize, paint: Paint) -> String {
    let leaf = entry.leaf.map_or_else(|| "?".to_string(), |leaf| leaf.to_string());
    let when = stamp(entry.moment.time);
    let deed = shown(&entry.moment.deed);
    match entry.verdict {
        Verdict::Authentic => format!("  {number:>5}  {leaf:>5}  {when:<16}  {deed}\n"),
        Verdict::Contested => {
            format!("  {number:>5}  {leaf:>5}  {when:<16}  {deed:<width$}  {}\n", paint.red("contested"))
        }
        Verdict::Rejected => {
            let line = format!("  {number:>5}  {leaf:>5}  {when:<16}  {deed:<width$}");
            format!("{}  {}\n", paint.dim(&line), paint.red("rejected"))
        }
    }
}

/// Text from the record, made safe to print.
///
/// The record is public and anyone can write to it, so a deed is untrusted input
/// even when its signature verifies. Control characters and the Unicode marks
/// that reorder text are replaced, and anything overlong is cut.
pub fn shown(text: &str) -> String {
    const LIMIT: usize = crate::pet::MAX_DEED_LEN;
    let unsafe_to_print = |c: char| {
        c.is_control()
            || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let mut out: String =
        text.chars().take(LIMIT).map(|c| if unsafe_to_print(c) { '?' } else { c }).collect();
    if text.chars().nth(LIMIT).is_some() {
        out.push('…');
    }
    out
}

/// `1024` as `1,024`.
pub fn grouped(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn plural(n: u32, noun: &str) -> String {
    let noun = match (n, noun) {
        (1, _) => noun.to_string(),
        (_, "entry") => "entries".to_string(),
        (_, "leaf") => "leaves".to_string(),
        (_, "hash") => "hashes".to_string(),
        _ => format!("{noun}s"),
    };
    format!("{} {noun}", grouped(n))
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Days since the epoch to a calendar date (Howard Hinnant's `civil_from_days`).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// `2026-12-24`, in UTC.
pub fn date(time: u64) -> String {
    let (year, month, day) = civil((time / 86_400) as i64);
    format!("{year:04}-{month:02}-{day:02}")
}

/// `2026-12-24 11:52`, in UTC.
pub fn stamp(time: u64) -> String {
    format!("{} {:02}:{:02}", date(time), time % 86_400 / 3600, time % 3600 / 60)
}

/// A length of time, roughly: `40 seconds`, `5 minutes`, `3 hours`, `2 days`.
pub fn span(seconds: u64) -> String {
    let (n, unit) = match seconds {
        0..60 => (seconds, "second"),
        60..3600 => (seconds / 60, "minute"),
        3600..86_400 => (seconds / 3600, "hour"),
        _ => (seconds / 86_400, "day"),
    };
    plural(n as u32, unit)
}

pub fn ago(now: u64, then: u64) -> String {
    match now.saturating_sub(then) {
        0..60 => "just now".to_string(),
        elapsed => format!("{} ago", span(elapsed)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(stamp(951_782_400 + 3600 + 120), "2000-02-29 01:02");
        assert_eq!(date(1_798_070_400), "2026-12-24");
        assert_eq!(date(4_102_444_799), "2099-12-31");
    }

    #[test]
    fn numbers_and_spans() {
        assert_eq!(grouped(7), "7");
        assert_eq!(grouped(1024), "1,024");
        assert_eq!(grouped(1_000_000), "1,000,000");
        assert_eq!(plural(1, "moment"), "1 moment");
        assert_eq!(plural(2, "entry"), "2 entries");
        assert_eq!(span(59), "59 seconds");
        assert_eq!(span(3600), "1 hour");
        assert_eq!(span(200_000), "2 days");
        assert_eq!(ago(100, 90), "just now");
        assert_eq!(ago(10_000, 100), "2 hours ago");
    }

    #[test]
    fn untrusted_text_cannot_drive_the_terminal() {
        assert_eq!(shown("fed strawberries"), "fed strawberries");
        assert_eq!(shown("fed\x1b[2J\x07 \u{202e}evil"), "fed?[2J? ?evil");
        let long = "x".repeat(500);
        assert_eq!(shown(&long).chars().count(), crate::pet::MAX_DEED_LEN + 1);
        assert!(shown(&long).ends_with('…'));
    }

    #[test]
    fn art_is_always_the_same_size() {
        for id0 in 0..4u8 {
            let look = Look::of(&[id0; 16]);
            for stage in [Stage::Hatchling, Stage::Grown, Stage::Elder] {
                for face in
                    [Face::Happy, Face::Fine, Face::Wanting, Face::Forlorn, Face::Confused, Face::Twin]
                {
                    for blink in [false, true] {
                        let art = creature(look, stage, face, blink);
                        assert_eq!(art.len(), ART_HEIGHT);
                        assert!(art.iter().all(|line| line.chars().count() == ART_WIDTH), "{art:?}");
                    }
                }
            }
        }
        let art = grave();
        assert_eq!(art.len(), ART_HEIGHT);
        assert!(art.iter().all(|line| line.chars().count() == ART_WIDTH), "{art:?}");
    }
}
