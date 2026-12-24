use mortal_pet::lms::{self, Lms};
use mortal_pet::mood::Life;
use mortal_pet::pet::{self, Error, Home, Moment, Pet};
use mortal_pet::record::{Record, Verdict};
use mortal_pet::render::{self, Paint, View, grouped, plural};
use mortal_pet::term::Screen;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

const HELP: &str = "\
mortal-pet: a pet whose life is an LMS key

  A height-10 LMS key can make 1,024 signatures and then no more.
  Every time you care for your pet, it signs the moment with one of them.

usage: mortal-pet [--home DIR] [--pet NAME] <command>

  hatch <name> [--mayfly]    a new pet with 1,024 moments (a mayfly gets 32)
  status                     how it is doing (the default)
  feed | walk | cuddle [..]  care for it, which spends a moment; extra words
                             are kept, as in: mortal-pet feed strawberries
  play                       keep it on screen
  log [--all]                everything it has been seen to do
  verify                     check every signature in its record
  list                       every pet there has been

  backup [FILE]              copy its key file somewhere safe
  restore [FILE] [--skip N]  put a copy back; --skip gives up N moments first

  publish [FILE]             write its public record out as one file
  witness <FILE> [--as NAME] take in a published record, yours or anyone's

  twin                       what a stranger could do with the public record
  twin <deed ..>             do it
  export <entry> [DIR]       write one moment out as raw RFC 8554 files

Pets live in ~/.mortal-pet, or in $MORTAL_PET_HOME.
";

type Result<T> = std::result::Result<T, Error>;

fn fail<T>(what: impl Into<String>) -> Result<T> {
    Err(Error::Other(what.into()))
}

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("mortal-pet: {err}");
            ExitCode::from(2)
        }
    }
}

fn run(args: Vec<String>) -> Result<ExitCode> {
    let mut args = args.into_iter().peekable();
    let mut home = None;
    let mut chosen = std::env::var("MORTAL_PET").ok().filter(|name| !name.is_empty());
    while let Some(flag) = args.next_if(|arg| arg.starts_with('-')) {
        match flag.as_str() {
            "--home" => {
                home =
                    Some(PathBuf::from(args.next().ok_or(Error::Other("--home needs a directory".into()))?))
            }
            "--pet" => chosen = Some(args.next().ok_or(Error::Other("--pet needs a name".into()))?),
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(ExitCode::SUCCESS);
            }
            "-V" | "--version" => {
                println!("mortal-pet {}", env!("CARGO_PKG_VERSION"));
                return Ok(ExitCode::SUCCESS);
            }
            other => return fail(format!("unknown option {other}; try --help")),
        }
    }
    let command = args.next().unwrap_or_else(|| "status".to_string());
    let words: Vec<String> = args.collect();
    if words.iter().any(|word| word == "--help" || word == "-h") {
        print!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    }
    let home = Home::locate(home)?;
    let paint = Paint::detect();
    let pet = || choose(&home, chosen.as_deref());

    match command.as_str() {
        "help" => {
            print!("{HELP}");
            Ok(ExitCode::SUCCESS)
        }
        "hatch" => hatch(&home, &words, paint),
        "list" => list(&home, paint),
        "status" => match home.pets()?.is_empty() {
            true => {
                println!("\n  Nobody lives here yet. To begin:\n\n      mortal-pet hatch <name>\n");
                Ok(ExitCode::SUCCESS)
            }
            false => show(&pet()?, paint),
        },
        "feed" => care(&pet()?, "fed", &words, paint),
        "walk" => care(&pet()?, "walked", &words, paint),
        "cuddle" => care(&pet()?, "cuddled", &words, paint),
        "play" => play(&pet()?, paint),
        "log" => log(&pet()?, &words, paint),
        "verify" => verify(&pet()?, paint),
        "backup" => backup(&pet()?, words.first().map(Path::new)),
        "restore" => restore(&pet()?, &words),
        "publish" => publish(&pet()?, words.first().map(Path::new)),
        "witness" => witness(&home, &words, paint),
        "twin" => twin(&pet()?, &words, paint),
        "export" => export(&pet()?, &words),
        other => fail(format!("unknown command {other}; try --help")),
    }
}

/// The pet a command is about: the one named, else the only one alive, else the only one.
fn choose(home: &Home, chosen: Option<&str>) -> Result<Pet> {
    if let Some(name) = chosen {
        return home.find(name);
    }
    let mut pets = home.pets()?;
    if pets.is_empty() {
        return fail("nobody lives here yet; try: mortal-pet hatch <name>");
    }
    if pets.len() > 1 {
        let alive = |pet: &Pet| Life::of(pet.key().ok().flatten().as_ref()).is_alive();
        let living: Vec<Pet> = pets.iter().filter(|pet| alive(pet)).cloned().collect();
        if living.len() == 1 {
            return Ok(living.into_iter().next().unwrap());
        }
        let names: Vec<String> = pets.iter().filter_map(|pet| Some(pet.birth().ok()?.name)).collect();
        return fail(format!("which pet? use --pet with one of: {}", names.join(", ")));
    }
    Ok(pets.remove(0))
}

fn hatch(home: &Home, words: &[String], paint: Paint) -> Result<ExitCode> {
    let mayfly = words.iter().any(|word| word == "--mayfly");
    let name: Vec<&str> = words.iter().filter(|word| !word.starts_with("--")).map(String::as_str).collect();
    if name.is_empty() {
        return fail("a pet needs a name: mortal-pet hatch <name>");
    }
    let lms = if mayfly { Lms::H5 } else { Lms::H10 };
    let pet = home.hatch(&name.join(" "), lms, pet::now())?;
    let birth = pet.birth()?;
    println!("\n  {} hatched, with {}.", paint.bold(&birth.name), plural(birth.total(), "moment"));
    show(&pet, paint)?;
    println!("  {}", paint.dim(&format!("Its life is in {}", pet.key_path().display())));
    println!();
    Ok(ExitCode::SUCCESS)
}

fn show(pet: &Pet, paint: Paint) -> Result<ExitCode> {
    let record = Record::read(pet)?;
    let key = pet.key()?;
    let view = View { record: &record, key: key.as_ref(), now: pet::now() };
    print!("{}", render::status(&view, paint, false));
    println!();
    Ok(ExitCode::SUCCESS)
}

fn care(pet: &Pet, verb: &str, words: &[String], paint: Paint) -> Result<ExitCode> {
    let name = pet.birth()?.name;
    let deed = std::iter::once(verb).chain(words.iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
    match pet.live(&deed, pet::now()) {
        Ok(lived) => {
            println!("\n  {name} was {}.", lived.moment.deed);
            let spent = format!("Leaf {} is spent, and will not sign again.", lived.leaf);
            println!("  {}", paint.dim(&spent));
            if lived.left == 0 {
                println!("\n  That was {name}'s last moment.");
            }
            show(pet, paint)
        }
        Err(Error::Dead) => {
            println!("\n  {name} has no moments left. There is nothing to sign this one with.\n");
            Ok(ExitCode::FAILURE)
        }
        Err(Error::Gone) => {
            println!("\n  There is no key for {name} here. Without one, nothing can be signed.\n");
            Ok(ExitCode::FAILURE)
        }
        Err(err) => Err(err),
    }
}

fn list(home: &Home, paint: Paint) -> Result<ExitCode> {
    let pets = home.pets()?;
    if pets.is_empty() {
        println!("\n  Nobody lives in {} yet.\n", home.root().display());
        return Ok(ExitCode::SUCCESS);
    }
    println!();
    for pet in pets {
        let birth = pet.birth()?;
        let total = birth.total();
        let state = match Life::of(pet.key().ok().flatten().as_ref()) {
            Life::Alive { spent, .. } => format!("{} of {} moments lived", grouped(spent), grouped(total)),
            Life::Dead => format!("lived all {} moments", grouped(total)),
            Life::Gone => format!("no key here, {} on record", plural(record_len(&pet), "moment")),
        };
        println!(
            "  {:<16}  born {}  {}",
            paint.bold(&format!("{:<16}", birth.name)),
            render::date(birth.born),
            state
        );
    }
    println!();
    Ok(ExitCode::SUCCESS)
}

fn record_len(pet: &Pet) -> u32 {
    let text = pet.moments_text().unwrap_or_default();
    text.lines().filter(|line| !line.is_empty() && !line.starts_with('#')).count() as u32
}

fn log(pet: &Pet, words: &[String], paint: Paint) -> Result<ExitCode> {
    let record = Record::read(pet)?;
    let last = if words.iter().any(|word| word == "--all") { None } else { Some(16) };
    println!();
    print!("{}", render::log(&record, last, paint));
    println!();
    Ok(ExitCode::SUCCESS)
}

fn verify(pet: &Pet, paint: Paint) -> Result<ExitCode> {
    let record = Record::read(pet)?;
    let public = &record.birth.public;
    let (authentic, contested, rejected) =
        (record.count(Verdict::Authentic), record.count(Verdict::Contested), record.count(Verdict::Rejected));
    println!();
    println!("  {} · {} · {}", paint.bold(&record.birth.name), public.lms.name(), public.ots.name());
    println!("  {}", paint.dim(&format!("public key {}", mortal_pet::hex::encode(&public.to_bytes()))));
    println!();
    println!("  {:>5}  authentic   valid signature, from a leaf that signed once", grouped(authentic as u32));
    if contested > 0 {
        println!(
            "  {:>5}  {}   valid signature, from a leaf that signed more than once",
            grouped(contested as u32),
            paint.red("contested")
        );
    }
    if rejected > 0 {
        println!("  {:>5}  {}    signature does not verify", grouped(rejected as u32), paint.red("rejected"));
    }
    println!();
    let doubtful =
        || record.entries.iter().enumerate().filter(|(_, entry)| entry.verdict != Verdict::Authentic);
    let width = render::deed_width(doubtful().map(|(_, entry)| entry));
    if contested + rejected > 0 {
        print!("{}", render::log_header(paint));
    }
    for (index, entry) in doubtful() {
        print!("{}", render::log_line(index + 1, entry, width, paint));
    }
    if contested > 0 {
        println!();
        println!("  Every contested line carries a signature that any LMS verifier will accept.");
        println!("  At most one line per leaf is {}'s. The record cannot say which.", record.birth.name);
    }
    if contested + rejected > 0 {
        println!();
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

fn backup(pet: &Pet, to: Option<&Path>) -> Result<ExitCode> {
    let name = pet.birth()?.name;
    let (path, next) = pet.backup(to)?;
    println!("\n  Saved {name}'s key as it is after {}:", plural(next, "moment"));
    println!("  {}\n", path.display());
    Ok(ExitCode::SUCCESS)
}

fn restore(pet: &Pet, words: &[String]) -> Result<ExitCode> {
    let name = pet.birth()?.name;
    let mut from = None;
    let mut skip = 0;
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--skip" => match words.next().and_then(|n| n.parse().ok()) {
                Some(n) => skip = n,
                None => return fail("--skip needs a number of moments"),
            },
            path => from = Some(Path::new(path)),
        }
    }
    let (path, next) = pet.restore_skipping(from, skip)?;
    println!("\n  Restored {name}'s key from {}", path.display());
    match skip {
        0 => println!("  It is as it was after {}.\n", plural(next, "moment")),
        _ => {
            println!(
                "  {} given up unlived. It carries on from leaf {next}.",
                capitalise(&plural(skip, "moment"))
            );
            println!("  If more than {skip} were lived since that copy was made, this was not enough.\n");
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn publish(pet: &Pet, to: Option<&Path>) -> Result<ExitCode> {
    let name = pet.birth()?.name;
    let slug = pet.dir().file_name().and_then(|name| name.to_str()).unwrap_or("pet").to_string();
    let to = to.map_or_else(|| PathBuf::from(format!("{slug}.petlog")), Path::to_path_buf);
    let published = pet.published()?;
    std::fs::write(&to, &published).map_err(|err| Error::Io(to.clone(), err))?;
    let moments = published.lines().skip_while(|line| *line != "---").count().saturating_sub(1);
    println!("\n  {name}'s public key and {}:", plural(moments as u32, "signed moment"));
    println!("  {}\n", to.display());
    println!(
        "  There is nothing secret in it. Anyone can check it with:  mortal-pet witness {}\n",
        to.display()
    );
    Ok(ExitCode::SUCCESS)
}

fn witness(home: &Home, words: &[String], paint: Paint) -> Result<ExitCode> {
    let mut from = None;
    let mut local = None;
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--as" => local = Some(words.next().ok_or(Error::Other("--as needs a name".into()))?.as_str()),
            path => from = Some(PathBuf::from(path)),
        }
    }
    let Some(from) = from else { return fail("witness needs a published record: mortal-pet witness <FILE>") };
    let published = std::fs::read_to_string(&from).map_err(|err| Error::Io(from.clone(), err))?;
    let (pet, outcome) = home.witness(&published, local)?;

    let record = Record::read(&pet)?;
    let name = &record.birth.name;
    println!();
    match outcome.newcomer {
        true => println!("  {name} is known here now, by its public record. Its key is somewhere else."),
        false => println!("  Compared with what was already known of {name}."),
    }
    println!(
        "  {} new to this copy of the record, {} already in it.",
        plural(outcome.added as u32, "line"),
        grouped(outcome.known as u32)
    );
    if outcome.skipped > 0 {
        println!("  {} too long to be moments, and left out.", plural(outcome.skipped as u32, "line"));
    }
    let (contested, rejected) = (record.contested().len(), record.count(Verdict::Rejected));
    println!();
    println!("  {:>5}  authentic", grouped(record.count(Verdict::Authentic) as u32));
    if contested > 0 {
        println!(
            "  {:>5}  {}, across {}",
            grouped(record.count(Verdict::Contested) as u32),
            paint.red("contested"),
            plural(contested as u32, "leaf")
        );
    }
    if rejected > 0 {
        println!("  {:>5}  {}", grouped(rejected as u32), paint.red("rejected"));
    }
    let slug = pet.dir().file_name().and_then(|name| name.to_str()).unwrap_or("pet").to_string();
    println!("\n  Look closer with:  mortal-pet --pet {slug} status | log | verify | twin\n");
    Ok(ExitCode::SUCCESS)
}

/// The evil twin. Reads `birth.pub` and `moments.log`; never opens `life.key`.
fn twin(pet: &Pet, words: &[String], paint: Paint) -> Result<ExitCode> {
    let record = Record::read(pet)?;
    let name = record.birth.name.clone();
    let leaks = record.leaks();

    println!();
    if leaks.is_empty() {
        println!("  Every leaf {name} has spent, it has spent once.");
        println!("  A stranger holding the public record can check its moments, and cannot add one.\n");
        return Ok(if words.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE });
    }
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    let rate = leaks[0].0.hashrate(workers);

    if words.is_empty() {
        let count = leaks.len() as u32;
        println!("  {name} has lived {} twice.", plural(count, "moment"));
        println!("  For each, the public record now holds two signatures from one one-time key,");
        println!("  and that is enough to make a third without the private key:\n");
        println!(
            "  {}",
            paint.dim(&format!(
                "{:>6}  {:>6}  {:>13}  {}",
                "leaf", "signed", "hashes needed", "on this machine"
            ))
        );
        for (leak, bits) in leaks {
            println!(
                "  {:>6}  {:>5}x  {:>13}  {}",
                leak.leaf(),
                leak.signatures(),
                format!("2^{bits:.1}"),
                eta(bits.exp2() / rate)
            );
        }
        println!("\n  To see it done:  mortal-pet twin bit the mail carrier\n");
        return Ok(ExitCode::SUCCESS);
    }

    let deed = pet::clean_deed(&words.join(" "))?;
    let (leak, bits) = record.weakest().expect("there is at least one contested leaf");
    let moment = Moment { time: pet::now(), deed };
    let odds = leak.odds();

    println!(
        "  The twin has no key. It has the public record, where leaf {} signed {} times.",
        leak.leaf(),
        leak.signatures()
    );
    println!(
        "  A new signature from that leaf should take about 2^{bits:.1} hashes: {}.\n",
        eta(bits.exp2() / rate)
    );

    let started = Instant::now();
    let live = std::io::stderr().is_terminal();
    let mut last_drawn = Instant::now() - Duration::from_secs(1);
    let found = leak.grind(&moment.message(), workers, |tried| {
        if live && last_drawn.elapsed() > Duration::from_millis(100) && tried > 0 {
            last_drawn = Instant::now();
            let chance = 1.0 - (-(tried as f64) * odds).exp();
            eprint!(
                "\r  2^{:.1} hashes tried in {:.0} s · {:.0}% of searches are over by now \x1b[K",
                (tried as f64).log2(),
                started.elapsed().as_secs_f64(),
                chance * 100.0
            );
        }
        true
    });
    if live {
        eprint!("\r\x1b[K");
    }
    let Some((sig, tried)) = found else { return fail("the search stopped without finding a signature") };

    let message = moment.message();
    if !lms::verify(&record.birth.public, &message, &sig) {
        return fail("the forged signature does not verify; this is a bug");
    }
    pet.witness(&moment, &sig)?;
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "  Forged in {seconds:.1} s with 2^{:.1} hashes and no private key.\n",
        (tried.max(1) as f64).log2()
    );
    println!("  {:>5}  {:<16}  {}", sig.q, render::stamp(moment.time), paint.red(&moment.deed));

    println!("\n  It is in the record now, and its signature verifies. {name} never did this.\n");
    if pet.key()?.is_none() {
        println!("  To pass this copy of the record on:  mortal-pet publish\n");
    }
    Ok(ExitCode::SUCCESS)
}

/// A duration someone can picture.
fn eta(seconds: f64) -> String {
    let (n, unit) = match seconds {
        s if s < 1.0 => return "under a second".to_string(),
        s if s < 90.0 => (s, "second"),
        s if s < 5400.0 => (s / 60.0, "minute"),
        s if s < 172_800.0 => (s / 3600.0, "hour"),
        s if s < 63_072_000.0 => (s / 86_400.0, "day"),
        s if s < 3.2e13 => (s / 31_536_000.0, "year"),
        _ => return "longer than anyone has".to_string(),
    };
    format!("about {}", plural(n.round() as u32, unit))
}

fn export(pet: &Pet, words: &[String]) -> Result<ExitCode> {
    let record = Record::read(pet)?;
    let number: usize = match words.first().and_then(|word| word.parse().ok()) {
        Some(number) if (1..=record.entries.len()).contains(&number) => number,
        _ => return fail("export needs an entry number from `mortal-pet log`"),
    };
    let entry = &record.entries[number - 1];
    let Some(sig) = entry.signature() else {
        return fail(format!("entry {number} has no readable signature"));
    };
    let dir = PathBuf::from(words.get(1).map_or(".", String::as_str));
    let slug = pet.dir().file_name().and_then(|name| name.to_str()).unwrap_or("pet").to_string();
    let public = &record.birth.public;
    let files: [(&str, Vec<u8>); 5] = [
        ("msg", entry.moment.message()),
        ("lms.pub", public.to_bytes()),
        ("lms.sig", sig.to_bytes()),
        ("hss.pub", public.to_hss_bytes()),
        ("hss.sig", sig.to_hss_bytes()),
    ];
    std::fs::create_dir_all(&dir).map_err(|err| Error::Io(dir.clone(), err))?;
    println!("\n  Entry {number}: leaf {}, \"{}\"\n", sig.q, render::shown(&entry.moment.deed));
    for (suffix, bytes) in files {
        let path = dir.join(format!("{slug}-{number}.{suffix}"));
        std::fs::write(&path, &bytes).map_err(|err| Error::Io(path.clone(), err))?;
        println!("  {:>5} bytes  {}", bytes.len(), path.display());
    }
    println!("\n  .lms files are a bare RFC 8554 LMS key and signature. .hss files wrap the");
    println!("  same bytes as single-level HSS, which is what most other verifiers take.\n");
    Ok(ExitCode::SUCCESS)
}

/// The pet on screen, taking keypresses, until told to stop.
fn play(pet: &Pet, paint: Paint) -> Result<ExitCode> {
    let screen = Screen::enter().map_err(|err| Error::Other(err.to_string()))?;
    let name = pet.birth()?.name;
    let mut said = String::new();
    let mut cached: Option<(Fingerprint, Record)> = None;
    let started = Instant::now();

    loop {
        // Reading the record means verifying it; only do that when it has changed.
        let print = fingerprint(pet);
        let record = match cached.take() {
            Some((seen, record)) if seen == print => record,
            _ => Record::read(pet)?,
        };
        let key = pet.key()?;
        let blink = started.elapsed().as_millis() / 400 % 12 == 0;
        let view = View { record: &record, key: key.as_ref(), now: pet::now() };
        let alive = view.life().is_alive();
        // The full screen is about 26 lines. On a shorter terminal, the map goes first.
        let roomy = screen.rows() >= if view.record.birth.total() > 64 { 27 } else { 20 };
        let mut frame = render::status_sized(&view, paint, blink, roomy);
        frame += &format!("\n  {said}\n\n");
        let keys = match alive {
            true => "f feed   w walk   c cuddle   b back up   r restore   q leave",
            false => "b back up   r restore   q leave",
        };
        frame += &format!("  {}\n", paint.dim(keys));
        screen.draw(&frame).map_err(|err| Error::Other(err.to_string()))?;
        cached = Some((print, record));

        let deed = match screen.key(400) {
            Some(b'q') | Some(0x03) | Some(0x1b) => break,
            Some(b'f') => "fed",
            Some(b'w') => "walked",
            Some(b'c') => "cuddled",
            Some(b'b') => {
                said = match pet.backup(None) {
                    Ok((_, next)) => format!("Saved {name}'s key as it is after {}.", plural(next, "moment")),
                    Err(err) => err.to_string(),
                };
                continue;
            }
            Some(b'r') => {
                said = match pet.restore(None) {
                    Ok((_, next)) => {
                        format!("Restored {name}'s key to how it was after {}.", plural(next, "moment"))
                    }
                    Err(err) => capitalise(&err.to_string()) + ".",
                };
                continue;
            }
            _ => continue,
        };
        said = match pet.live(deed, pet::now()) {
            Ok(lived) if lived.left == 0 => format!("{name} was {deed}. That was its last moment."),
            Ok(lived) => format!("{name} was {deed}. Leaf {} is spent.", lived.leaf),
            Err(Error::Dead) => format!("{name} has no moments left."),
            Err(Error::Gone) => format!("There is no key for {name} here."),
            Err(err) => err.to_string(),
        };
    }
    drop(screen);
    Ok(ExitCode::SUCCESS)
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |first| first.to_uppercase().chain(chars).collect())
}

type Fingerprint = Option<(u64, std::time::SystemTime)>;

fn fingerprint(pet: &Pet) -> Fingerprint {
    let meta = std::fs::metadata(pet.moments_path()).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}
