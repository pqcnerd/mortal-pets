# Mortal Pet

[![ci](https://github.com/pqcnerd/mortal-pets/actions/workflows/ci.yml/badge.svg)](https://github.com/pqcnerd/mortal-pets/actions/workflows/ci.yml)

A Tamagotchi whose life is an LMS key.

An [LMS](https://www.rfc-editor.org/rfc/rfc8554) private key is a tree of one-time signing keys. A tree of
height 10 has 1,024 leaves, so the key can sign 1,024 times and then never again. Mortal Pet gives a key
like that a name and a face. Every time you feed, walk or cuddle your pet, it signs the moment with one
leaf. When the leaves run out, it dies.

![Pixel, a pet 183 moments into a life of 1,024](docs/pixel.svg)

The pet does not die of neglect. It dies of being cared for. A meal, a walk and a cuddle every day gets you
341 days. An afternoon of enthusiastic cuddling gets you an afternoon.

There is exactly one piece of state: a counter in a file that says which leaf comes next. The scheme is
only secure if that counter never goes backwards, and nothing in the cryptography can check. If you restore
the file from a backup and carry on, the pet signs with leaves it has already used, and that is enough for
a stranger with no key to start signing in its name:

![The same pet after a restore, with a red twin beside it](docs/twin.svg)

That counter is the single most annoying thing about deploying LMS for real. This is a toy for feeling why.

## Try it

It needs Rust 1.85 or later and a Unix. It was written on Linux; macOS should work and is untested.

```console
$ cargo install --git https://github.com/pqcnerd/mortal-pets
$ mortal-pet hatch Pixel
$ mortal-pet feed strawberries
$ mortal-pet walk by the river
$ mortal-pet cuddle
$ mortal-pet            # how is it doing?
$ mortal-pet play       # keep it on screen: f, w, c to care for it
```

Impatient? `mortal-pet hatch Dot --mayfly` makes a pet with a height-5 key: 32 moments, start to finish.

| command | what it does |
|---|---|
| `hatch <name> [--mayfly]` | generate a key and grow its tree |
| `status` (or nothing) | the pet, its needs, and every leaf of its life |
| `feed`, `walk`, `cuddle` `[words]` | sign a moment; extra words are kept in the record |
| `play` | full-screen, single keypresses |
| `log [--all]` | the public record of signed moments |
| `verify` | check every signature in the record |
| `backup [file]`, `restore [file]` | copy the key file out, and put a copy back |
| `restore --skip <n>` | put a copy back and give up `n` moments, which is the safe way |
| `publish [file]` | the public key and the record as one file, to give to anyone |
| `witness <file> [--as name]` | take in a published record: add a stranger's pet, or compare copies |
| `twin`, `twin <deed>` | what a stranger can forge, and forging it |
| `export <entry> [dir]` | one moment as raw RFC 8554 bytes, for other verifiers |
| `list` | every pet there has been |

Pets live in `~/.mortal-pet`, or `$MORTAL_PET_HOME`. With more than one alive, pick with `--pet <name>`.

## How to ruin everything

A responsible owner keeps backups.

```console
$ mortal-pet backup
  Saved Pixel's key as it is after 183 moments:
  ~/.mortal-pet/pixel/backups/moment-0183.key
```

Life goes on for five more moments. Then a disk dies, or a laptop is replaced, or someone is just being
careful, and the backup comes back:

```console
$ mortal-pet restore
  Restored Pixel's key from ~/.mortal-pet/pixel/backups/moment-0183.key
  It is as it was after 183 moments.

$ mortal-pet
  ...
  Pixel does not remember its last 5 moments. The world does.
```

Nothing is broken yet. The key thinks leaf 183 is next. The world has already seen leaf 183 sign. So far
that is only a disagreement. Then you do the natural thing:

```console
$ mortal-pet cuddle on the couch
  Pixel was cuddled on the couch.
  Leaf 183 is spent, and will not sign again.
```

It already had been. After a few more moments:

```console
$ mortal-pet twin
  Pixel has lived 5 moments twice.
  For each, the public record now holds two signatures from one one-time key,
  and that is enough to make a third without the private key:

    leaf  signed  hashes needed  on this machine
     183      2x         2^35.3  about 4 minutes
     184      2x         2^40.3  about 2 hours
     185      2x         2^32.7  about 39 seconds
     186      2x         2^26.8  under a second
     187      2x         2^36.4  about 8 minutes

$ mortal-pet twin bit the mail carrier
  The twin has no key. It has the public record, where leaf 186 signed 2 times.
  A new signature from that leaf should take about 2^26.8 hashes: under a second.

  Forged in 0.2 s with 2^23.3 hashes and no private key.

    186  2026-12-24 17:53  bit the mail carrier

  It is in the record now, and its signature verifies. Pixel never did this.
```

`twin` reads two files, `birth.pub` and `moments.log`. It never opens the key. The signature it produces is
an ordinary LMS signature, and any conforming verifier accepts it:

```console
$ mortal-pet verify
    183  authentic   valid signature, from a leaf that signed once
     11  contested   valid signature, from a leaf that signed more than once

  entry   leaf  when (UTC)        deed
    184    183  2026-12-24 17:52  walked to the park            contested
    ...
    189    183  2026-12-24 17:52  cuddled on the couch          contested
    192    186  2026-12-24 17:52  walked nowhere in particular  contested
    194    186  2026-12-24 17:53  bit the mail carrier          contested

  Every contested line carries a signature that any LMS verifier will accept.
  At most one line per leaf is Pixel's. The record cannot say which.
```

Notice what `verify` can and cannot do. It can see that a leaf signed twice, because it happens to hold
the whole record. A verifier shown only entry 194 sees a valid signature from Pixel's key and nothing else.
The pet's needs are computed from the record too, so a twin that forges `fed` makes a hungry pet look fed.

There are other ways to get here. Edit `next` downwards in the key file. Copy the pet to a second machine
and care for it on both. Clone the VM it lives on. Or let it die, then restore a backup: it comes back,
and every moment it has left is one it has already lived.

## The stranger

The twin does not need your machine. Everything it uses is public, and `publish` puts it in one file:

```console
$ mortal-pet publish
  Pixel's public key and 194 signed moments:
  pixel.petlog

  There is nothing secret in it. Anyone can check it with:  mortal-pet witness pixel.petlog
```

Send that to anyone. On their machine, where no key has ever been:

```console
$ mortal-pet witness pixel.petlog
  Pixel is known here now, by its public record. Its key is somewhere else.
  194 lines new to this copy of the record, 0 already in it.

    183  authentic
     11  contested, across 5 leaves

  Look closer with:  mortal-pet --pet pixel status | log | verify | twin

$ mortal-pet feed
  There is no key for Pixel here. Without one, nothing can be signed.

$ mortal-pet twin chewed the sofa
  ...
  Forged in 0.4 s with 2^25.7 hashes and no private key.
```

They cannot feed your pet. They can make it have chewed the sofa.

`witness` is also how reuse gets caught at all. Take the two-machines case: the pet's directory is copied
to a laptop, key included, and lives a different moment on each. Each machine's record is spotless.
Every signature in it verifies, every leaf signed once. It is only when somebody holds both records that
leaf 183 is seen to have signed two things:

```console
$ mortal-pet witness from-the-laptop.petlog
  Compared with what was already known of Pixel.
  1 line new to this copy of the record, 183 already in it.

    183  authentic
      2  contested, across 1 leaf
```

A verifier that sees one signature at a time never finds out. Catching reuse takes a log that everyone
writes to and somebody reads, which is a much bigger thing than a signature scheme.

## What is going on

### One-time signatures

Each leaf is an [LM-OTS](https://www.rfc-editor.org/rfc/rfc8554#section-4) key: 34 hash chains, each 255
steps long. The private key is the start of every chain and the public key is a hash of the ends.
To sign, hash the message into 32 bytes, and for each byte reveal the chain value that many steps along.
Anyone can walk a chain forward, so a verifier finishes each chain and checks that the ends match.
Nobody can walk a chain backward.

On its own that would let a forger *raise* any byte of the hash by walking further. So the last two chains
sign a checksum that goes down whenever a message byte goes up. With one signature in hand, changing
anything means walking at least one chain backward, and you cannot.

With two signatures from the same leaf, a forger holds the lower of two positions on every chain. Both the
message bytes and the checksum were low in at least one of them, so there is room to move in both
directions. The forger picks a message and tries random values for the signature's randomizer until the
hash lands entirely at or above what they hold. Then they walk forward from there. That attack is
[`src/forge.rs`](src/forge.rs).

How long it takes depends heavily on which two hashes the leaf happened to sign, so `twin` computes the
odds exactly for each leaf. Roughly, for the parameter set used here (`LMOTS_SHA256_N32_W8`):

| signatures from one leaf | hashes to forge another (median) | middle 80% of leaves |
|---|---|---|
| 1 | 2^256 | |
| 2 | 2^36 | 2^30 to 2^45 |
| 3 | 2^21 | 2^16 to 2^26 |
| 4 | 2^14 | 2^11 to 2^18 |
| 5 | 2^11 | 2^9 to 2^13 |

A recent laptop does about 2^27 of these hashes a second. A forger also gets to choose the easiest leaf: restore
a backup that is five moments stale and the cheapest of the five is typically around 2^30.

Reuse is contained, for what that is worth. Leaves that signed once stay exactly as secure as they were.
The twin can only speak in the moments you lived twice.

### The tree

The [LMS](https://www.rfc-editor.org/rfc/rfc8554#section-5) public key is the root of a Merkle tree over
all 1,024 one-time public keys. A signature is a one-time signature, plus the leaf number, plus the ten
sibling hashes that connect that leaf to the root. The grid in the status screen is the bottom row of the
tree: one cell per leaf, in order.

Everything is derived from a 32-byte seed, so the private key stays small. That is also why leaves cannot
be destroyed as they are used. The seed can always regenerate them, and the only thing that says "do not"
is the counter.

### The counter

A pet is a directory:

| file | |
|---|---|
| `life.key` | **Private.** The seed and `next`, the first unspent leaf. Plain text; have a look. |
| `birth.pub` | Public. The LMS public key, a name and a date. |
| `moments.log` | Public. One line per moment: time, deed, signature. |
| `tree.cache` | Public. The Merkle tree, so that signing does not regrow it. |
| `backups/` | Copies of `life.key`. See above. |

`mortal-pet publish` writes the two public files as one `.petlog`. A pet taken in with `witness` is the
same directory without a `life.key`.

Signing a moment ([`Pet::live`](src/pet.rs)) goes in this order:

1. Take a lock, so two processes cannot read the same `next`.
2. Read `next` from disk, not from memory.
3. Write `next + 1`, `fsync` it, rename it into place, `fsync` the directory.
4. Only now compute the signature and append it to the record.

If the machine dies between 3 and 4, a leaf is gone and nobody ever sees what it signed. The status screen
shows that as a lost moment. That is the right way round: the other order, sign and then save, fails by
handing out the same leaf twice. When the last leaf is spent the seed is erased from the file.

All of that care protects against crashes and races. None of it protects against the owner of the file
putting an older copy back, because the older copy is a perfectly valid key file.

### Coming back from a backup without a twin

The safe way to use a stale copy of an LMS key is to skip ahead past anything it could possibly have
signed since:

```console
$ mortal-pet restore --skip 20
  Restored Pixel's key from ~/.mortal-pet/pixel/backups/moment-0183.key
  20 moments given up unlived. It carries on from leaf 203.
  If more than 20 were lived since that copy was made, this was not enough.
```

The five moments Pixel forgot stay lived once. Fifteen more are skipped and never lived at all, which is
the price of a margin, and nobody can forge anything. The last line of the output is the catch: the key
cannot know how far ahead is far enough. Whoever restores it has to know, and has to be right.

Going forward costs moments and nothing else. Going back costs the key.

## If you are deploying LMS or XMSS for real

- Update the counter on stable storage before a signature leaves the signer. Not after, not "soon".
- Do not back up signing state. If you need redundancy, give each signer its own disjoint range of leaves,
  or its own subtree under an HSS root, decided at key generation. Never two copies of one counter.
- If state has to be restored, skip ahead by more than could have been signed, and accept the loss.
- VM snapshots, container images, filesystem rollbacks and disk clones are all backups.
- Verifiers cannot detect reuse. A signature from a reused leaf looks like any other.
- This is why NIST SP 800-208 wants these keys generated and held in hardware that will not export them.

## Do not take my word for it

- The implementation passes the [RFC 8554 Appendix F](https://www.rfc-editor.org/rfc/rfc8554#appendix-F)
  test cases: both signatures verify, and the keys regenerate from the published seeds
  ([`tests/rfc8554.rs`](tests/rfc8554.rs)).
- [`hbs-lms`](https://crates.io/crates/hbs-lms), an unrelated implementation, accepts the pet's signatures
  and the twin's forgeries alike ([`tests/interop.rs`](tests/interop.rs)).
- `mortal-pet export <entry>` writes the message, public key and signature as raw bytes, bare LMS and
  wrapped as single-level HSS, for any other verifier you would rather trust.
- The ordering in "The counter" is tested by violence: [`tests/crash.rs`](tests/crash.rs) kills the program
  at 120 arbitrary points mid-moment. A typical run loses about 35 moments and reuses no leaf.
- The record is input from strangers. [`tests/hostile.rs`](tests/hostile.rs) mangles one 1,500 ways and
  checks that reading it never crashes, never accepts a moment the key did not sign, and never lets a
  terminal escape sequence through to the screen.

```console
$ cargo test
```

## Caveats

This is a toy and a teaching aid. It should not hold a key you care about.

- The seed sits in a plain text file. The code makes no attempt at constant-time behaviour or at keeping
  secrets out of swap.
- "The world" starts out as a file next to the key. If you roll back the whole directory, record
  included, before publishing it to anyone, you have rolled back the world and no twin appears. Real
  verifiers do not offer that, and neither does anyone you already sent a `.petlog` to.
- Timestamps are whatever the clock said, and the twin picks its own.
- Signing the *same* message with the same leaf twice gives away nothing, because signing here is
  deterministic. It takes two different moments to make a twin.

## Layout

| | |
|---|---|
| [`src/lms.rs`](src/lms.rs) | LM-OTS and LMS: key generation, signing, verification |
| [`src/pet.rs`](src/pet.rs) | the key file, the counter, backup and restore |
| [`src/record.rs`](src/record.rs) | the public record as a verifier reads it |
| [`src/forge.rs`](src/forge.rs) | forging from a reused leaf, and the exact odds of it |
| [`src/mood.rs`](src/mood.rs), [`src/render.rs`](src/render.rs), [`src/term.rs`](src/term.rs) | the pet itself |
| [`src/main.rs`](src/main.rs) | the command line |

The pictures above are made by `docs/ansi2svg.py` from the program's own output.

## License

MIT
