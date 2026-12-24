//! What a stranger can do when a leaf has signed twice.
//!
//! Nothing in this module touches a private key. It takes a public key and some
//! signatures, which is exactly what any verifier holds, and produces new
//! signatures that [`crate::lms::verify`] accepts.
//!
//! # Why reuse is fatal
//!
//! An LM-OTS signature reveals, for each of the `p` hash chains, the value at one
//! position. The position is a digit of the message hash. Chains only run forward,
//! so a revealed value at position `a` gives away every position `>= a` and none
//! below it.
//!
//! One signature is safe because of the checksum: the last few chains encode the
//! sum of how far the other chains were *not* walked. To raise any message digit
//! you would have to lower a checksum digit, and you cannot walk a chain backwards.
//!
//! Two signatures on the same leaf break that argument. The stranger now holds, for
//! every chain, the *lower* of two positions. Message digits and checksum digits
//! were each low in at least one signature, so there is slack on both sides. Any
//! message whose digits all land at or above those floors can be signed by walking
//! forward from what was revealed. The stranger picks the message, then tries
//! randomizers until its hash lands in that region.
//!
//! For `W8` that takes around 2^36 hashes with two signatures and around 2^20 with
//! three. The numbers vary a lot from leaf to leaf, which is why [`Leak::odds`]
//! computes them exactly.

use crate::lms::{self, Hash, Id, Lmots, Lms, N, PublicKey, Signature};
use sha2::{Digest, Sha256};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

/// Everything the world has learned about one leaf's one-time key.
pub struct Leak {
    id: Id,
    q: u32,
    ots: Lmots,
    lms: Lms,
    /// The lowest position revealed on each chain.
    floor: Vec<u8>,
    /// The chain values at those positions.
    known: Vec<Hash>,
    /// The leaf's authentication path, which every signature carries in the clear.
    path: Vec<Hash>,
    /// How many different message hashes this leaf has signed.
    signatures: usize,
}

impl Leak {
    /// Pool what a set of signatures gives away. Signatures that do not verify, or
    /// that belong to a different leaf than the first valid one, are ignored.
    pub fn gather<'a>(
        public: &PublicKey,
        signed: impl IntoIterator<Item = (&'a [u8], &'a Signature)>,
    ) -> Option<Leak> {
        let mut leak: Option<Leak> = None;
        let mut seen: Vec<Hash> = Vec::new();
        for (message, sig) in signed {
            if !lms::verify(public, message, sig) {
                continue;
            }
            let hash = lms::message_hash(&public.id, sig.q, &sig.c, message);
            let digits = lms::digits(&hash, sig.ots);
            let values = sig.y.chunks_exact(N).map(|y| y.try_into().unwrap());
            match &mut leak {
                None => {
                    seen.push(hash);
                    leak = Some(Leak {
                        id: public.id,
                        q: sig.q,
                        ots: sig.ots,
                        lms: sig.lms,
                        floor: digits,
                        known: values.collect(),
                        path: sig.path.clone(),
                        signatures: 1,
                    });
                }
                Some(leak) if leak.q == sig.q && !seen.contains(&hash) => {
                    seen.push(hash);
                    leak.signatures += 1;
                    for (i, value) in values.enumerate() {
                        if digits[i] < leak.floor[i] {
                            leak.floor[i] = digits[i];
                            leak.known[i] = value;
                        }
                    }
                }
                Some(_) => {}
            }
        }
        leak
    }

    pub fn leaf(&self) -> u32 {
        self.q
    }

    /// How many distinct signatures were pooled. One is harmless. Two is not.
    pub fn signatures(&self) -> usize {
        self.signatures
    }

    /// The exact probability that a uniformly random message hash can be signed
    /// from the leaked chain values.
    ///
    /// Each message digit must be at or above its floor, and so must each digit of
    /// the checksum, which is a function of the sum of the message digits. So: run
    /// a small dynamic program over that sum, keeping only the probability mass
    /// where every message digit clears its floor, then add up the sums whose
    /// checksum digits clear theirs.
    pub fn odds(&self) -> f64 {
        let w = self.ots.w();
        let top = self.ots.top() as usize;
        let message_digits = self.ots.message_digits();
        let radix = (top + 1) as f64;

        // mass[s] = P(all digits so far clear their floors, and sum of (top - digit) == s)
        let mut mass = vec![0f64; top * message_digits + 1];
        mass[0] = 1.0;
        let mut prefix = vec![0f64; mass.len() + 1];
        for &floor in &self.floor[..message_digits] {
            let span = top - floor as usize; // (top - digit) may be anything in 0..=span
            for s in 0..mass.len() {
                prefix[s + 1] = prefix[s] + mass[s];
            }
            for s in 0..mass.len() {
                mass[s] = (prefix[s + 1] - prefix[s.saturating_sub(span)]) / radix;
            }
        }

        let mut buf = [0u8; N + 2];
        let mut odds = 0.0;
        for (sum, &p) in mass.iter().enumerate() {
            buf[N..].copy_from_slice(&lms::checksum(sum as u32, self.ots));
            let clears = (message_digits..self.ots.p()).all(|i| lms::coef(&buf, i, w) >= self.floor[i]);
            if clears {
                odds += p;
            }
        }
        odds
    }

    /// Expected number of hashes to forge one signature, as a power of two.
    pub fn work_bits(&self) -> f64 {
        -self.odds().log2()
    }

    /// Can this message hash be signed by walking forward from the leaked values?
    fn admits(&self, hash: &Hash) -> bool {
        let w = self.ots.w();
        let top = self.ots.top();
        let message_digits = self.ots.message_digits();
        let mut sum = 0u32;
        for i in 0..message_digits {
            let digit = lms::coef(hash, i, w);
            if digit < self.floor[i] {
                return false;
            }
            sum += (top - digit) as u32;
        }
        let mut buf = [0u8; N + 2];
        buf[N..].copy_from_slice(&lms::checksum(sum, self.ots));
        (message_digits..self.ots.p()).all(|i| lms::coef(&buf, i, w) >= self.floor[i])
    }

    /// Sign `message` under randomizer `c`, if the leak happens to allow it.
    pub fn sign_with(&self, c: &Hash, message: &[u8]) -> Option<Signature> {
        let hash = lms::message_hash(&self.id, self.q, c, message);
        if !self.admits(&hash) {
            return None;
        }
        let digits = lms::digits(&hash, self.ots);
        let mut y = Vec::with_capacity(N * self.ots.p());
        for (i, &stop) in digits.iter().enumerate() {
            y.extend(lms::chain(&self.id, self.q, i, &self.known[i], self.floor[i], stop));
        }
        Some(Signature { q: self.q, ots: self.ots, c: *c, y, lms: self.lms, path: self.path.clone() })
    }

    /// Search for a randomizer under which `message` can be signed.
    ///
    /// `watch` is called a few times a second with the number of hashes tried so
    /// far; returning `false` abandons the search. On success, returns the forged
    /// signature and the number of hashes it took.
    pub fn grind(
        &self,
        message: &[u8],
        workers: usize,
        mut watch: impl FnMut(u64) -> bool,
    ) -> Option<(Signature, u64)> {
        const BATCH: u64 = 1 << 14;
        let tried = AtomicU64::new(0);
        let stop = AtomicBool::new(false);
        let found: Mutex<Option<Signature>> = Mutex::new(None);

        thread::scope(|scope| {
            for _ in 0..workers.max(1) {
                scope.spawn(|| {
                    // I || q || D_MESG || C || message, with C walked like a counter
                    // from a random starting point.
                    let mut input = Vec::with_capacity(22 + N + message.len());
                    input.extend(self.id);
                    input.extend(self.q.to_be_bytes());
                    input.extend([0x81, 0x81]);
                    let mut c = [0u8; N];
                    if getrandom::fill(&mut c).is_err() {
                        stop.store(true, Ordering::Relaxed);
                        return;
                    }
                    input.extend(c);
                    input.extend(message);
                    let mut counter = u64::from_be_bytes(c[..8].try_into().unwrap());
                    while !stop.load(Ordering::Relaxed) {
                        for _ in 0..BATCH {
                            counter = counter.wrapping_add(1);
                            input[22..30].copy_from_slice(&counter.to_be_bytes());
                            let hash: Hash = Sha256::digest(&input).into();
                            if self.admits(&hash) {
                                let c: Hash = input[22..22 + N].try_into().unwrap();
                                *found.lock().unwrap() = self.sign_with(&c, message);
                                stop.store(true, Ordering::Relaxed);
                                break;
                            }
                        }
                        tried.fetch_add(BATCH, Ordering::Relaxed);
                    }
                });
            }
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(20));
                if !watch(tried.load(Ordering::Relaxed)) {
                    stop.store(true, Ordering::Relaxed);
                }
            }
        });

        let signature = found.into_inner().unwrap()?;
        Some((signature, tried.load(Ordering::Relaxed)))
    }

    /// Hashes per second this machine manages on the search, measured briefly.
    pub fn hashrate(&self, workers: usize) -> f64 {
        // Search for a message nothing admits: a leak with every floor at the top.
        let hopeless = Leak {
            id: self.id,
            q: self.q,
            ots: self.ots,
            lms: self.lms,
            floor: vec![self.ots.top(); self.ots.p()],
            known: Vec::new(),
            path: Vec::new(),
            signatures: 0,
        };
        let started = std::time::Instant::now();
        let window = Duration::from_millis(120);
        let mut last = 0;
        hopeless.grind(b"mortal-pet/1\n0000000000\nbenchmark", workers, |tried| {
            last = tried;
            started.elapsed() < window
        });
        last as f64 / started.elapsed().as_secs_f64()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lms::{PrivateKey, Tree, sign, verify};

    fn setup(ots: Lmots) -> (PrivateKey, Tree, PublicKey) {
        let key = PrivateKey { lms: Lms::H5, ots, id: [3; 16], seed: [9; N] };
        let tree = Tree::grow(&key);
        let public = tree.public_key(&key);
        (key, tree, public)
    }

    fn leak(public: &PublicKey, messages: &[Vec<u8>], sigs: &[Signature]) -> Leak {
        Leak::gather(public, messages.iter().map(Vec::as_slice).zip(sigs)).unwrap()
    }

    fn reuse(q: u32, times: usize) -> (PublicKey, Vec<Vec<u8>>, Vec<Signature>) {
        let (key, tree, public) = setup(Lmots::W8);
        let messages: Vec<Vec<u8>> = (0..times).map(|n| format!("moment {n}").into_bytes()).collect();
        let sigs = messages.iter().map(|m| sign(&key, &tree, q, m)).collect();
        (public, messages, sigs)
    }

    #[test]
    fn one_signature_gives_nothing_away() {
        let (public, messages, sigs) = reuse(11, 1);
        let leak = leak(&public, &messages, &sigs);
        assert_eq!(leak.signatures(), 1);
        // The only hash that fits is the one already signed: a 2^-256 event.
        assert!(leak.work_bits() > 255.0, "work was 2^{}", leak.work_bits());
        // And the leak can at least reproduce what it was given.
        let again = leak.sign_with(&sigs[0].c, &messages[0]).unwrap();
        assert_eq!(again, sigs[0]);
    }

    #[test]
    fn each_reuse_makes_forgery_cheaper() {
        let (public, messages, sigs) = reuse(11, 5);
        let work: Vec<f64> = (1..=5).map(|n| leak(&public, &messages[..n], &sigs[..n]).work_bits()).collect();
        assert!(work.windows(2).all(|pair| pair[1] <= pair[0]), "{work:?}");
        assert!(work[1] < 80.0, "{work:?}");
        assert!(work[4] < 20.0, "{work:?}");
    }

    #[test]
    fn a_stranger_forges_from_a_reused_leaf() {
        let (public, messages, sigs) = reuse(20, 5);
        let leak = leak(&public, &messages, &sigs);
        assert_eq!(leak.signatures(), 5);

        let lie = b"something the key holder never signed";
        let (forged, tried) = leak.grind(lie, 4, |_| true).expect("search gave up");
        assert!(tried > 0);
        assert!(verify(&public, lie, &forged));
        assert_eq!(forged.q, 20);
        assert!(!sigs.iter().any(|s| s.c == forged.c));
        // Still bound to its message like any other signature.
        assert!(!verify(&public, b"something else", &forged));
    }

    #[test]
    fn predicted_odds_match_observed_odds() {
        let (public, messages, sigs) = reuse(2, 6);
        let leak = leak(&public, &messages, &sigs);
        let odds = leak.odds();
        let trials = 400_000u32;
        let mut hits = 0u32;
        let mut c = [0u8; N];
        for n in 0..trials {
            c[..4].copy_from_slice(&n.to_be_bytes());
            if leak.sign_with(&c, b"probe").is_some() {
                hits += 1;
            }
        }
        let expected = odds * trials as f64;
        assert!(expected > 30.0, "too few expected hits ({expected}) to compare");
        let spread = 5.0 * expected.sqrt();
        assert!((hits as f64 - expected).abs() < spread, "predicted {expected:.1} hits, saw {hits}");
    }

    #[test]
    fn forgery_works_for_other_winternitz_widths() {
        let (key, tree, public) = setup(Lmots::W4);
        let messages: Vec<Vec<u8>> = (0..40).map(|n| format!("m{n}").into_bytes()).collect();
        let sigs: Vec<Signature> = messages.iter().map(|m| sign(&key, &tree, 7, m)).collect();
        let leak = leak(&public, &messages, &sigs);
        assert!(leak.work_bits() < 22.0, "work was 2^{}", leak.work_bits());
        let (forged, _) = leak.grind(b"lie", 4, |_| true).unwrap();
        assert!(verify(&public, b"lie", &forged));
    }

    #[test]
    fn signatures_from_other_leaves_and_bad_signatures_are_ignored() {
        let (key, tree, public) = setup(Lmots::W8);
        let a = sign(&key, &tree, 1, b"a");
        let b = sign(&key, &tree, 2, b"b");
        let mut bent = sign(&key, &tree, 1, b"c");
        bent.y[0] ^= 1;
        let pool: Vec<(&[u8], &Signature)> = vec![(b"a", &a), (b"b", &b), (b"c", &bent), (b"a", &a)];
        let leak = Leak::gather(&public, pool).unwrap();
        assert_eq!(leak.leaf(), 1);
        assert_eq!(leak.signatures(), 1);
    }

    #[test]
    fn the_search_can_be_abandoned() {
        let (public, messages, sigs) = reuse(11, 1);
        let leak = leak(&public, &messages, &sigs);
        assert!(leak.grind(b"never", 2, |_| false).is_none());
    }
}
