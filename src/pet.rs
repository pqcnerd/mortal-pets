//! A pet: an LMS key with a name, and the one number that keeps it alive.
//!
//! A pet is a directory:
//!
//! | file          | what it is                                                        |
//! |---------------|-------------------------------------------------------------------|
//! | `life.key`    | Private. The seed, and `next`: the first leaf not yet spent.      |
//! | `birth.pub`   | Public. The LMS public key, with a name and a date of birth.      |
//! | `moments.log` | Public. Every signed moment the world has witnessed.              |
//! | `tree.cache`  | Public. The Merkle tree, kept so signing does not regrow it.      |
//!
//! The two public files travel together as one: [`Pet::published`] writes them out
//! as a single text file, and [`Home::witness`] reads such a file in, on any machine,
//! with no key anywhere near it.
//!
//! `next` is the whole of the pet's memory. The cryptography cannot tell which
//! leaves have been used; only this number can, and it is only as trustworthy as
//! the file it sits in. [`Pet::live`] is careful with it. Nothing can make whoever
//! owns the file be careful with it.

use crate::hex;
use crate::lms::{self, Hash, Id, Lmots, Lms, PrivateKey, PublicKey, Signature, Tree};
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const KEY_FILE: &str = "life.key";
const BIRTH_FILE: &str = "birth.pub";
const MOMENTS_FILE: &str = "moments.log";
const TREE_FILE: &str = "tree.cache";
const LOCK_FILE: &str = "lock";
const BACKUP_DIR: &str = "backups";

const MOMENT_TAG: &str = "mortal-pet/1";
/// Separates the birth certificate from the moments in a published record.
const RECORD_RULE: &str = "---";
/// No honest line of the record comes near this. Longer ones are not worth reading.
const MAX_LINE_LEN: usize = 4096;
pub const MAX_DEED_LEN: usize = 120;
pub const MAX_NAME_LEN: usize = 16;

#[derive(Debug)]
pub enum Error {
    /// Every leaf is spent. There is nothing left to sign with.
    Dead,
    /// The key file is not there.
    Gone,
    Io(PathBuf, io::Error),
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Dead => write!(f, "the key is spent"),
            Error::Gone => write!(f, "the key file is missing"),
            Error::Io(path, err) => write!(f, "{}: {err}", path.display()),
            Error::Other(what) => write!(f, "{what}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

fn io_at(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |err| Error::Io(path.to_path_buf(), err)
}

fn other(what: impl Into<String>) -> Error {
    Error::Other(what.into())
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The private state: a seed that never changes and a counter that must never go back.
#[derive(Clone)]
pub struct Key {
    pub name: String,
    pub lms: Lms,
    pub ots: Lmots,
    pub id: Id,
    /// Erased when the last leaf is spent.
    pub seed: Option<Hash>,
    /// The first unspent leaf. Leaves below this are gone, signed or not.
    pub next: u32,
}

impl Key {
    pub fn left(&self) -> u32 {
        match self.seed {
            Some(_) => self.lms.leaves().saturating_sub(self.next),
            None => 0,
        }
    }

    fn to_text(&self) -> String {
        let seed = match &self.seed {
            Some(seed) => hex::encode(seed),
            None => "spent".to_string(),
        };
        format!(
            "# This file is {name}'s life. Each moment spends one leaf of an LMS key, and\n\
             # `next` is the only record of which leaves are spent. Moving `next` forward\n\
             # loses moments. Moving it back, by hand or by restoring an older copy of\n\
             # this file, is worse.\n\
             mortal-pet-key: 1\n\
             name: {name}\n\
             lms: {lms}\n\
             lmots: {ots}\n\
             id: {id}\n\
             seed: {seed}\n\
             next: {next}\n",
            name = self.name,
            lms = self.lms.name(),
            ots = self.ots.name(),
            id = hex::encode(&self.id),
            next = self.next,
        )
    }

    pub fn from_text(text: &str) -> Option<Key> {
        let fields = fields(text);
        if fields.get("mortal-pet-key")? != "1" {
            return None;
        }
        let seed = match fields.get("seed")?.as_str() {
            "spent" => None,
            seed => Some(hex::decode_array(seed)?),
        };
        Some(Key {
            name: fields.get("name")?.clone(),
            lms: Lms::from_name(fields.get("lms")?)?,
            ots: Lmots::from_name(fields.get("lmots")?)?,
            id: hex::decode_array(fields.get("id")?)?,
            seed,
            next: fields.get("next")?.parse().ok()?,
        })
    }
}

/// The public half: who this pet is, as far as the world is concerned.
#[derive(Clone, Debug)]
pub struct Birth {
    pub name: String,
    pub born: u64,
    pub public: PublicKey,
}

impl Birth {
    pub fn total(&self) -> u32 {
        self.public.lms.leaves()
    }

    fn to_text(&self) -> String {
        format!(
            "mortal-pet-birth: 1\nname: {}\nborn: {}\nlms: {}\nlmots: {}\nid: {}\nroot: {}\n",
            self.name,
            self.born,
            self.public.lms.name(),
            self.public.ots.name(),
            hex::encode(&self.public.id),
            hex::encode(&self.public.root),
        )
    }

    pub fn from_text(text: &str) -> Option<Birth> {
        let fields = fields(text);
        if fields.get("mortal-pet-birth")? != "1" {
            return None;
        }
        Some(Birth {
            name: fields.get("name")?.clone(),
            born: fields.get("born")?.parse().ok()?,
            public: PublicKey {
                lms: Lms::from_name(fields.get("lms")?)?,
                ots: Lmots::from_name(fields.get("lmots")?)?,
                id: hex::decode_array(fields.get("id")?)?,
                root: hex::decode_array(fields.get("root")?)?,
            },
        })
    }
}

/// `key: value` lines. `#` starts a comment.
fn fields(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| (key.trim().to_string(), value.trim().to_string()))
        .collect()
}

/// Something that happened to the pet, at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moment {
    pub time: u64,
    pub deed: String,
}

impl Moment {
    /// The exact bytes that get signed.
    pub fn message(&self) -> Vec<u8> {
        format!("{MOMENT_TAG}\n{}\n{}", self.time, self.deed).into_bytes()
    }

    /// One line of the public record.
    pub fn to_line(&self, sig: &Signature) -> String {
        format!("{}\t{}\t{}\n", self.time, self.deed, hex::encode(&sig.to_bytes()))
    }

    pub fn from_line(line: &str) -> Option<(Moment, Signature)> {
        let mut parts = line.split('\t');
        let time = parts.next()?.parse().ok()?;
        let deed = parts.next()?.to_string();
        let sig = Signature::from_bytes(&hex::decode(parts.next()?.trim())?)?;
        if parts.next().is_some() {
            return None;
        }
        Some((Moment { time, deed }, sig))
    }
}

/// Deeds are one line of ordinary text.
pub fn clean_deed(deed: &str) -> Result<String> {
    let deed = deed.split_whitespace().collect::<Vec<_>>().join(" ");
    if deed.is_empty() {
        return Err(other("a moment needs something to have happened in it"));
    }
    if deed.len() > MAX_DEED_LEN {
        return Err(other(format!("a moment is at most {MAX_DEED_LEN} bytes of text")));
    }
    if deed.chars().any(char::is_control) {
        return Err(other("a moment cannot contain control characters"));
    }
    Ok(deed)
}

fn clean_name(name: &str) -> Result<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_');
    if name.is_empty() || name.len() > MAX_NAME_LEN || !name.chars().all(fits) {
        return Err(other(format!(
            "a name is 1 to {MAX_NAME_LEN} letters, digits, spaces, dashes or underscores"
        )));
    }
    Ok(name)
}

fn slug(name: &str) -> String {
    name.to_ascii_lowercase().replace(' ', "-")
}

/// Where pets live.
pub struct Home {
    root: PathBuf,
}

impl Home {
    /// `explicit`, else `$MORTAL_PET_HOME`, else `~/.mortal-pet`.
    pub fn locate(explicit: Option<PathBuf>) -> Result<Home> {
        let root = match explicit.or_else(|| std::env::var_os("MORTAL_PET_HOME").map(PathBuf::from)) {
            Some(root) => root,
            None => {
                let home = std::env::var_os("HOME")
                    .ok_or_else(|| other("cannot find a home directory; set MORTAL_PET_HOME"))?;
                PathBuf::from(home).join(".mortal-pet")
            }
        };
        Ok(Home { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Every pet that was ever hatched here, alive or not, oldest first.
    pub fn pets(&self) -> Result<Vec<Pet>> {
        let listing = match fs::read_dir(&self.root) {
            Ok(listing) => listing,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(Error::Io(self.root.clone(), err)),
        };
        let mut pets: Vec<(u64, Pet)> = listing
            .filter_map(|entry| entry.ok())
            .map(|entry| Pet { dir: entry.path() })
            .filter_map(|pet| Some((pet.birth().ok()?.born, pet)))
            .collect();
        pets.sort_by(|a, b| (a.0, &a.1.dir).cmp(&(b.0, &b.1.dir)));
        Ok(pets.into_iter().map(|(_, pet)| pet).collect())
    }

    pub fn find(&self, name: &str) -> Result<Pet> {
        let nobody = || other(format!("there is no pet called {name} in {}", self.root.display()));
        let pet = Pet { dir: self.root.join(slug(&clean_name(name).map_err(|_| nobody())?)) };
        match pet.birth() {
            Ok(_) => Ok(pet),
            Err(_) => Err(nobody()),
        }
    }

    /// Take in a published record: somebody's pet, seen from outside.
    ///
    /// A pet that is not here yet is added, without a key, under `local_name` or
    /// its own name. For one that is here already, moments this copy of the
    /// record has not seen are added to it. Nothing is verified on the way in.
    /// Two copies of a record that each look fine can disagree once put together,
    /// and putting them together is the only way anyone finds out.
    pub fn witness(&self, published: &str, local_name: Option<&str>) -> Result<(Pet, Witnessed)> {
        let (certificate, moments) = published
            .split_once(&format!("\n{RECORD_RULE}\n"))
            .ok_or_else(|| other("that is not a published record"))?;
        let birth = Birth::from_text(certificate).ok_or_else(|| other("that is not a published record"))?;
        if clean_name(&birth.name).ok().as_deref() != Some(birth.name.as_str()) {
            return Err(other("the record's name is not one a pet can have"));
        }
        let local = clean_name(local_name.unwrap_or(&birth.name))?;
        let pet = Pet { dir: self.root.join(slug(&local)) };

        let newcomer = !pet.dir.exists();
        if newcomer {
            fs::create_dir_all(&pet.dir).map_err(io_at(&pet.dir))?;
            write_atomically(&pet.path(MOMENTS_FILE), record_header(&birth.name).as_bytes(), false)?;
            write_atomically(&pet.path(BIRTH_FILE), birth.to_text().as_bytes(), false)?;
        } else if pet.birth().map(|here| here.public).ok() != Some(birth.public.clone()) {
            return Err(other(format!(
                "{} here is a different pet with a different key; use --as to give this one another name",
                local
            )));
        }

        let _lock = pet.lock()?;
        let known = pet.moments_text()?;
        let mut seen: std::collections::HashSet<&str> = known.lines().map(str::trim_end).collect();
        let mut outcome = Witnessed { newcomer, added: 0, known: 0, skipped: 0 };
        let mut fresh = String::new();
        for line in moments.lines().map(str::trim_end) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            } else if line.len() > MAX_LINE_LEN {
                outcome.skipped += 1;
            } else if seen.insert(line) {
                outcome.added += 1;
                fresh += line;
                fresh.push('\n');
            } else {
                outcome.known += 1;
            }
        }
        pet.append(&fresh)?;
        Ok((pet, outcome))
    }

    /// Generate a key, grow its tree, and write the pet to disk.
    pub fn hatch(&self, name: &str, lms: Lms, now: u64) -> Result<Pet> {
        let name = clean_name(name)?;
        let dir = self.root.join(slug(&name));
        if dir.exists() {
            return Err(other(format!("there has already been a {name} ({})", dir.display())));
        }
        let secret = PrivateKey::generate(lms, Lmots::W8).map_err(io_at(&dir))?;
        let tree = Tree::grow(&secret);
        let birth = Birth { name: name.clone(), born: now, public: tree.public_key(&secret) };
        let key = Key { name, lms, ots: secret.ots, id: secret.id, seed: Some(secret.seed), next: 0 };

        fs::create_dir_all(&dir).map_err(io_at(&dir))?;
        let pet = Pet { dir };
        write_atomically(&pet.path(TREE_FILE), &tree.to_bytes(), false)?;
        write_atomically(&pet.path(MOMENTS_FILE), record_header(&birth.name).as_bytes(), false)?;
        pet.write_key(&key)?;
        // The birth certificate goes last: a pet exists once it has one.
        write_atomically(&pet.path(BIRTH_FILE), birth.to_text().as_bytes(), false)?;
        Ok(pet)
    }
}

fn record_header(name: &str) -> String {
    format!(
        "# Everything {name} has been seen to do. One moment per line:\n\
         # time, deed, LMS signature (RFC 8554), separated by tabs.\n\
         # This file is public. Anyone holding birth.pub can check it.\n"
    )
}

/// What came of taking in a published record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Witnessed {
    /// The pet was not known here before.
    pub newcomer: bool,
    /// Lines this copy of the record did not have.
    pub added: usize,
    /// Lines it already had.
    pub known: usize,
    /// Lines too long to be moments.
    pub skipped: usize,
}

/// What came of living a moment.
pub struct Lived {
    pub moment: Moment,
    /// The leaf that was spent on it.
    pub leaf: u32,
    /// Leaves remaining afterwards.
    pub left: u32,
}

/// A handle on one pet's directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pet {
    dir: PathBuf,
}

impl Pet {
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.join(file)
    }

    pub fn key_path(&self) -> PathBuf {
        self.path(KEY_FILE)
    }

    pub fn moments_path(&self) -> PathBuf {
        self.path(MOMENTS_FILE)
    }

    pub fn birth(&self) -> Result<Birth> {
        let path = self.path(BIRTH_FILE);
        let text = fs::read_to_string(&path).map_err(io_at(&path))?;
        Birth::from_text(&text).ok_or_else(|| other(format!("{} is not a birth certificate", path.display())))
    }

    /// The private state as it is on disk right now, or `None` if the file is gone.
    pub fn key(&self) -> Result<Option<Key>> {
        let path = self.key_path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(Error::Io(path, err)),
        };
        match Key::from_text(&text) {
            Some(key) => Ok(Some(key)),
            None => Err(other(format!("{} is not a key file", path.display()))),
        }
    }

    fn write_key(&self, key: &Key) -> Result<()> {
        write_atomically(&self.key_path(), key.to_text().as_bytes(), true)
    }

    /// Spend one leaf on a moment.
    ///
    /// The order of operations is the point of the whole exercise:
    ///
    /// 1. Take a lock, so two processes cannot both read the same `next`.
    /// 2. Read `next` from disk. Never trust a copy held in memory.
    /// 3. Write `next + 1` and force it to stable storage.
    /// 4. Only then sign with leaf `next`, and let the signature out.
    ///
    /// If the machine dies between 3 and 4, a leaf is burned and nobody ever sees
    /// what it would have signed. That is a lost moment, and it is the cheap way
    /// to fail. The other order fails by signing twice.
    pub fn live(&self, deed: &str, now: u64) -> Result<Lived> {
        let deed = clean_deed(deed)?;
        let _lock = self.lock()?;
        let birth = self.birth()?;
        let mut key = self.key()?.ok_or(Error::Gone)?;
        let Some(seed) = key.seed else { return Err(Error::Dead) };
        if key.next >= key.lms.leaves() {
            return Err(Error::Dead);
        }
        if (key.id, key.lms, key.ots) != (birth.public.id, birth.public.lms, birth.public.ots) {
            return Err(other(format!("that key is not {}'s", birth.name)));
        }
        let secret = PrivateKey { lms: key.lms, ots: key.ots, id: key.id, seed };
        let mut tree = self.tree(&secret, &birth.public)?;

        let leaf = key.next;
        key.next += 1;
        if key.next == key.lms.leaves() {
            key.seed = None;
        }
        self.write_key(&key)?;
        // From here on the leaf is spent, whatever happens next.

        let moment = Moment { time: now, deed };
        let message = moment.message();
        let mut sig = lms::sign(&secret, &tree, leaf, &message);
        if !lms::verify(&birth.public, &message, &sig) {
            // A damaged cache gives a bad authentication path. The path is public
            // and the one-time signature is deterministic, so trying again with a
            // regrown tree reveals nothing new.
            tree = self.regrow(&secret, &birth.public)?;
            sig = lms::sign(&secret, &tree, leaf, &message);
        }
        self.witness(&moment, &sig)?;
        Ok(Lived { moment, leaf, left: key.left() })
    }

    /// Add a signed moment to the public record.
    ///
    /// This needs no key and checks nothing. The record is the world's memory, and
    /// the world writes down whatever it is shown. Checking is for readers.
    pub fn witness(&self, moment: &Moment, sig: &Signature) -> Result<()> {
        self.append(&moment.to_line(sig))
    }

    /// Append whole lines to the record and force them to stable storage.
    fn append(&self, lines: &str) -> Result<()> {
        use std::io::{Read, Seek, SeekFrom};
        if lines.is_empty() {
            return Ok(());
        }
        let path = self.moments_path();
        let mut file =
            OpenOptions::new().read(true).append(true).create(true).open(&path).map_err(io_at(&path))?;
        // A crash can leave the last line cut short. Start on a fresh one, so the
        // damage stays in the line that was already lost.
        let mut last = [b'\n'];
        if file.seek(SeekFrom::End(-1)).is_ok() {
            file.read_exact(&mut last).map_err(io_at(&path))?;
        }
        let lines = if last == [b'\n'] { lines.to_string() } else { format!("\n{lines}") };
        file.write_all(lines.as_bytes()).map_err(io_at(&path))?;
        file.sync_all().map_err(io_at(&path))
    }

    /// The public half of the pet as one piece of text: the birth certificate, a
    /// rule, and every line of the record. There is nothing secret in it.
    pub fn published(&self) -> Result<String> {
        let mut out = self.birth()?.to_text();
        out += RECORD_RULE;
        out.push('\n');
        for line in self.moments_text()?.lines().filter(|line| !line.is_empty() && !line.starts_with('#')) {
            out += line;
            out.push('\n');
        }
        Ok(out)
    }

    pub fn moments_text(&self) -> Result<String> {
        let path = self.moments_path();
        match fs::read_to_string(&path) {
            Ok(text) => Ok(text),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(err) => Err(Error::Io(path, err)),
        }
    }

    fn tree(&self, secret: &PrivateKey, public: &PublicKey) -> Result<Tree> {
        let cached = fs::read(self.path(TREE_FILE)).ok().and_then(|b| Tree::from_bytes(secret.lms, &b));
        match cached {
            Some(tree) if tree.root() == &public.root => Ok(tree),
            _ => self.regrow(secret, public),
        }
    }

    fn regrow(&self, secret: &PrivateKey, public: &PublicKey) -> Result<Tree> {
        let tree = Tree::grow(secret);
        if tree.root() != &public.root {
            return Err(other("the key file does not match the birth certificate"));
        }
        write_atomically(&self.path(TREE_FILE), &tree.to_bytes(), false)?;
        Ok(tree)
    }

    /// Copy the key file somewhere safe. Returns where, and the value of `next` it holds.
    pub fn backup(&self, to: Option<&Path>) -> Result<(PathBuf, u32)> {
        let _lock = self.lock()?;
        let key = self.key()?.ok_or(Error::Gone)?;
        let to = match to {
            Some(to) => to.to_path_buf(),
            None => {
                let dir = self.path(BACKUP_DIR);
                fs::create_dir_all(&dir).map_err(io_at(&dir))?;
                dir.join(format!("moment-{:04}.key", key.next))
            }
        };
        write_atomically(&to, key.to_text().as_bytes(), true)?;
        Ok((to, key.next))
    }

    /// Put a copy of the key file back. With no path, the most recent backup.
    ///
    /// This does exactly what it says and nothing more. In particular it does not
    /// ask how many moments have been lived since the copy was made.
    pub fn restore(&self, from: Option<&Path>) -> Result<(PathBuf, u32)> {
        self.restore_skipping(from, 0)
    }

    /// Put a copy of the key file back, and move `next` forward by `skip` first.
    ///
    /// This is how a stale copy of a stateful key is meant to be used: give up
    /// more leaves than could possibly have been signed since the copy was made.
    /// The key cannot know how many that is. Whoever restores it has to.
    pub fn restore_skipping(&self, from: Option<&Path>, skip: u32) -> Result<(PathBuf, u32)> {
        let _lock = self.lock()?;
        let from = match from {
            Some(from) => from.to_path_buf(),
            None => self.backups()?.pop().ok_or_else(|| other("there are no backups to restore"))?,
        };
        let text = fs::read_to_string(&from).map_err(io_at(&from))?;
        let key =
            Key::from_text(&text).ok_or_else(|| other(format!("{} is not a key file", from.display())))?;
        let birth = self.birth()?;
        if key.id != birth.public.id {
            return Err(other(format!("that key is not {}'s", birth.name)));
        }
        if skip == 0 {
            write_atomically(&self.key_path(), text.as_bytes(), true)?;
            return Ok((from, key.next));
        }
        let mut key = key;
        key.next = key.next.saturating_add(skip).min(key.lms.leaves());
        if key.next == key.lms.leaves() {
            key.seed = None;
        }
        self.write_key(&key)?;
        Ok((from, key.next))
    }

    /// Backups made by [`Pet::backup`], oldest first.
    pub fn backups(&self) -> Result<Vec<PathBuf>> {
        let dir = self.path(BACKUP_DIR);
        let listing = match fs::read_dir(&dir) {
            Ok(listing) => listing,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(Error::Io(dir, err)),
        };
        let mut found: Vec<(std::time::SystemTime, PathBuf)> = listing
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "key"))
            .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
            .collect();
        found.sort();
        Ok(found.into_iter().map(|(_, path)| path).collect())
    }

    #[cfg(unix)]
    fn lock(&self) -> Result<File> {
        use std::os::fd::AsRawFd;
        let path = self.path(LOCK_FILE);
        let file =
            OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(io_at(&path))?;
        // SAFETY: flock is given a descriptor that stays open for the call. The lock
        // is released when the returned File is dropped.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(Error::Io(path, io::Error::last_os_error()));
        }
        self.sweep();
        Ok(file)
    }

    /// Remove half-written files left by a process that died. Only called with
    /// the lock held, when nobody else can be in the middle of writing one.
    fn sweep(&self) {
        let Ok(listing) = fs::read_dir(&self.dir) else { return };
        for entry in listing.filter_map(|entry| entry.ok()) {
            let name = entry.file_name();
            let leftover = name
                .to_str()
                .and_then(|name| name.rsplit_once(".tmp"))
                .is_some_and(|(_, pid)| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()));
            if leftover {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    #[cfg(not(unix))]
    fn lock(&self) -> Result<File> {
        let path = self.path(LOCK_FILE);
        OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(io_at(&path))
    }
}

/// Write a file so that it is either entirely the old contents or entirely the new,
/// and is on stable storage before this returns.
fn write_atomically(path: &Path, contents: &[u8], private: bool) -> Result<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".tmp{}", std::process::id()));
    let tmp = PathBuf::from(tmp);

    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;

    let written = (|| {
        let mut file = options.open(&tmp)?;
        file.write_all(contents)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        // The rename is not durable until the directory is.
        #[cfg(unix)]
        File::open(dir)?.sync_all()?;
        Ok(())
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written.map_err(io_at(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_text_round_trips() {
        let key = Key {
            name: "Pixel".into(),
            lms: Lms::H10,
            ots: Lmots::W8,
            id: [1; 16],
            seed: Some([2; 32]),
            next: 37,
        };
        let again = Key::from_text(&key.to_text()).unwrap();
        assert_eq!((again.name.as_str(), again.next, again.seed), ("Pixel", 37, Some([2; 32])));
        assert_eq!(again.left(), 1024 - 37);

        let spent = Key { seed: None, next: 1024, ..key };
        let again = Key::from_text(&spent.to_text()).unwrap();
        assert_eq!((again.seed, again.left()), (None, 0));
        assert!(Key::from_text("name: Pixel\n").is_none());
    }

    #[test]
    fn moment_lines_round_trip() {
        let secret = PrivateKey { lms: Lms::H5, ots: Lmots::W8, id: [1; 16], seed: [2; 32] };
        let tree = Tree::grow(&secret);
        let moment = Moment { time: 1_800_000_000, deed: "fed strawberries".into() };
        let sig = lms::sign(&secret, &tree, 4, &moment.message());
        let line = moment.to_line(&sig);
        assert_eq!(Moment::from_line(line.trim_end()), Some((moment, sig)));
        assert_eq!(Moment::from_line("12\tfed"), None);
        assert_eq!(Moment::from_line("soon\tfed\t00"), None);
    }

    #[test]
    fn deeds_and_names_are_tidied() {
        assert_eq!(clean_deed("  fed   the  good stuff ").unwrap(), "fed the good stuff");
        assert!(clean_deed("   ").is_err());
        assert!(clean_deed(&"x".repeat(MAX_DEED_LEN + 1)).is_err());
        assert_eq!(clean_name(" Sir  Pounce ").unwrap(), "Sir Pounce");
        assert_eq!(slug("Sir Pounce"), "sir-pounce");
        assert!(clean_name("../etc").is_err());
        assert!(clean_name("").is_err());
    }
}
