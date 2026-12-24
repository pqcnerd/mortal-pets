//! LMS and LM-OTS signatures over SHA-256, as specified in RFC 8554.
//!
//! This layer is deliberately stateless. [`sign`] takes the leaf index `q` as an
//! argument and trusts the caller never to pass the same one twice. Keeping that
//! promise is the whole difficulty of LMS, and it is somebody else's job: see
//! [`crate::pet`] for how it is kept, and [`crate::forge`] for what happens when
//! it is not.

use sha2::{Digest, Sha256};
use std::thread;

/// Hash output length in bytes.
pub const N: usize = 32;
pub type Hash = [u8; N];
/// The 16-byte key pair identifier `I`.
pub type Id = [u8; 16];

const D_PBLC: u16 = 0x8080;
const D_MESG: u16 = 0x8181;
const D_LEAF: u16 = 0x8282;
const D_INTR: u16 = 0x8383;
/// Domain separator for deriving the randomizer `C` from the seed. RFC 8554 leaves
/// the choice of `C` to the signer; this is what the reference implementation does.
const D_RAND: u16 = 0xFFFD;

/// LM-OTS parameter sets (RFC 8554 §4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lmots {
    W1,
    W2,
    W4,
    W8,
}

impl Lmots {
    pub const fn typecode(self) -> u32 {
        match self {
            Lmots::W1 => 1,
            Lmots::W2 => 2,
            Lmots::W4 => 3,
            Lmots::W8 => 4,
        }
    }

    pub const fn from_typecode(code: u32) -> Option<Self> {
        match code {
            1 => Some(Lmots::W1),
            2 => Some(Lmots::W2),
            3 => Some(Lmots::W4),
            4 => Some(Lmots::W8),
            _ => None,
        }
    }

    /// Winternitz parameter: bits per digit.
    pub const fn w(self) -> usize {
        match self {
            Lmots::W1 => 1,
            Lmots::W2 => 2,
            Lmots::W4 => 4,
            Lmots::W8 => 8,
        }
    }

    /// Number of hash chains.
    pub const fn p(self) -> usize {
        match self {
            Lmots::W1 => 265,
            Lmots::W2 => 133,
            Lmots::W4 => 67,
            Lmots::W8 => 34,
        }
    }

    /// Left shift applied to the checksum.
    pub const fn ls(self) -> u32 {
        match self {
            Lmots::W1 => 7,
            Lmots::W2 => 6,
            Lmots::W4 => 4,
            Lmots::W8 => 0,
        }
    }

    /// The last position on a chain, `2^w - 1`. The public key sits here.
    pub const fn top(self) -> u8 {
        ((1u16 << self.w()) - 1) as u8
    }

    /// How many of the `p` chains encode the message hash; the rest encode its checksum.
    pub const fn message_digits(self) -> usize {
        N * 8 / self.w()
    }

    pub const fn name(self) -> &'static str {
        match self {
            Lmots::W1 => "LMOTS_SHA256_N32_W1",
            Lmots::W2 => "LMOTS_SHA256_N32_W2",
            Lmots::W4 => "LMOTS_SHA256_N32_W4",
            Lmots::W8 => "LMOTS_SHA256_N32_W8",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Lmots::W1, Lmots::W2, Lmots::W4, Lmots::W8].into_iter().find(|o| o.name() == name)
    }
}

/// LMS parameter sets (RFC 8554 §5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lms {
    H5,
    H10,
    H15,
    H20,
    H25,
}

impl Lms {
    pub const fn typecode(self) -> u32 {
        match self {
            Lms::H5 => 5,
            Lms::H10 => 6,
            Lms::H15 => 7,
            Lms::H20 => 8,
            Lms::H25 => 9,
        }
    }

    pub const fn from_typecode(code: u32) -> Option<Self> {
        match code {
            5 => Some(Lms::H5),
            6 => Some(Lms::H10),
            7 => Some(Lms::H15),
            8 => Some(Lms::H20),
            9 => Some(Lms::H25),
            _ => None,
        }
    }

    pub const fn height(self) -> usize {
        match self {
            Lms::H5 => 5,
            Lms::H10 => 10,
            Lms::H15 => 15,
            Lms::H20 => 20,
            Lms::H25 => 25,
        }
    }

    /// Number of leaves, which is the number of signatures the key can ever make.
    pub const fn leaves(self) -> u32 {
        1 << self.height()
    }

    pub const fn name(self) -> &'static str {
        match self {
            Lms::H5 => "LMS_SHA256_M32_H5",
            Lms::H10 => "LMS_SHA256_M32_H10",
            Lms::H15 => "LMS_SHA256_M32_H15",
            Lms::H20 => "LMS_SHA256_M32_H20",
            Lms::H25 => "LMS_SHA256_M32_H25",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Lms::H5, Lms::H10, Lms::H15, Lms::H20, Lms::H25].into_iter().find(|l| l.name() == name)
    }
}

/// Digit `i` of `bytes`, read as a string of `w`-bit integers (RFC 8554 §3.1.3).
pub(crate) fn coef(bytes: &[u8], i: usize, w: usize) -> u8 {
    let per_byte = 8 / w;
    let shift = 8 - w * (i % per_byte + 1);
    ((bytes[i / per_byte] as u16 >> shift) & ((1 << w) - 1)) as u8
}

/// The checksum of a message hash, as its two serialized bytes (RFC 8554 §4.4).
pub(crate) fn checksum(sum: u32, ots: Lmots) -> [u8; 2] {
    ((sum << ots.ls()) as u16).to_be_bytes()
}

/// Where a signature stops on each of the `p` chains: the Winternitz digits of the
/// message hash, followed by the digits of its checksum.
pub fn digits(message_hash: &Hash, ots: Lmots) -> Vec<u8> {
    let w = ots.w();
    let mut buf = [0u8; N + 2];
    buf[..N].copy_from_slice(message_hash);
    let sum = (0..ots.message_digits()).map(|i| (ots.top() - coef(&buf, i, w)) as u32).sum();
    buf[N..].copy_from_slice(&checksum(sum, ots));
    (0..ots.p()).map(|i| coef(&buf, i, w)).collect()
}

/// Walk chain `i` of leaf `q` from position `from` to position `to`.
///
/// Anyone can walk a chain forward. Nobody can walk it back. A signature is a set
/// of positions partway along each chain; the public key is the far end of all of them.
pub fn chain(id: &Id, q: u32, i: usize, start: &Hash, from: u8, to: u8) -> Hash {
    let mut buf = [0u8; 16 + 4 + 2 + 1 + N];
    buf[..16].copy_from_slice(id);
    buf[16..20].copy_from_slice(&q.to_be_bytes());
    buf[20..22].copy_from_slice(&(i as u16).to_be_bytes());
    let mut tmp = *start;
    for j in from..to {
        buf[22] = j;
        buf[23..].copy_from_slice(&tmp);
        tmp = Sha256::digest(buf).into();
    }
    tmp
}

/// `Q = H(I || q || D_MESG || C || message)`: the hash an LM-OTS key actually signs.
pub fn message_hash(id: &Id, q: u32, c: &Hash, message: &[u8]) -> Hash {
    let mut h = Sha256::new();
    h.update(id);
    h.update(q.to_be_bytes());
    h.update(D_MESG.to_be_bytes());
    h.update(c);
    h.update(message);
    h.finalize().into()
}

/// Start of chain `i` at leaf `q`, derived from the seed (RFC 8554 Appendix A).
fn secret(id: &Id, q: u32, i: u16, seed: &Hash) -> Hash {
    let mut h = Sha256::new();
    h.update(id);
    h.update(q.to_be_bytes());
    h.update(i.to_be_bytes());
    h.update([0xff]);
    h.update(seed);
    h.finalize().into()
}

fn public_key_hasher(id: &Id, q: u32) -> Sha256 {
    let mut h = Sha256::new();
    h.update(id);
    h.update(q.to_be_bytes());
    h.update(D_PBLC.to_be_bytes());
    h
}

/// The LM-OTS public key of leaf `q`: a hash over the far ends of its chains.
fn ots_public(id: &Id, q: u32, seed: &Hash, ots: Lmots) -> Hash {
    let mut h = public_key_hasher(id, q);
    for i in 0..ots.p() {
        let x = secret(id, q, i as u16, seed);
        h.update(chain(id, q, i, &x, 0, ots.top()));
    }
    h.finalize().into()
}

/// The LM-OTS public key a signature implies, found by finishing every chain.
fn ots_candidate(id: &Id, q: u32, ots: Lmots, c: &Hash, y: &[u8], message: &[u8]) -> Hash {
    let d = digits(&message_hash(id, q, c, message), ots);
    let mut h = public_key_hasher(id, q);
    for (i, yi) in y.chunks_exact(N).enumerate() {
        let yi: &Hash = yi.try_into().unwrap();
        h.update(chain(id, q, i, yi, d[i], ots.top()));
    }
    h.finalize().into()
}

fn leaf_hash(id: &Id, node: u32, ots_public: &Hash) -> Hash {
    let mut h = Sha256::new();
    h.update(id);
    h.update(node.to_be_bytes());
    h.update(D_LEAF.to_be_bytes());
    h.update(ots_public);
    h.finalize().into()
}

fn interior_hash(id: &Id, node: u32, left: &Hash, right: &Hash) -> Hash {
    let mut h = Sha256::new();
    h.update(id);
    h.update(node.to_be_bytes());
    h.update(D_INTR.to_be_bytes());
    h.update(left);
    h.update(right);
    h.finalize().into()
}

/// An LMS private key in its compact form: every one-time key is derived from `seed`.
///
/// Note what is missing: the counter. Which leaves have been spent is not part of
/// the key material, and the cryptography cannot tell you.
#[derive(Clone)]
pub struct PrivateKey {
    pub lms: Lms,
    pub ots: Lmots,
    pub id: Id,
    pub seed: Hash,
}

impl PrivateKey {
    pub fn generate(lms: Lms, ots: Lmots) -> std::io::Result<Self> {
        let mut id = [0u8; 16];
        let mut seed = [0u8; N];
        let entropy = |e: getrandom::Error| std::io::Error::other(e.to_string());
        getrandom::fill(&mut id).map_err(entropy)?;
        getrandom::fill(&mut seed).map_err(entropy)?;
        Ok(PrivateKey { lms, ots, id, seed })
    }
}

impl Drop for PrivateKey {
    fn drop(&mut self) {
        // Best effort. This is a toy; see the README before borrowing it for anything real.
        self.seed.fill(0);
    }
}

/// An LMS public key: the root of the Merkle tree over all one-time public keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey {
    pub lms: Lms,
    pub ots: Lmots,
    pub id: Id,
    pub root: Hash,
}

impl PublicKey {
    pub const LEN: usize = 4 + 4 + 16 + N;

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::LEN);
        out.extend(self.lms.typecode().to_be_bytes());
        out.extend(self.ots.typecode().to_be_bytes());
        out.extend(self.id);
        out.extend(self.root);
        out
    }

    /// As a one-level HSS public key, the form most other tools expect.
    pub fn to_hss_bytes(&self) -> Vec<u8> {
        [&1u32.to_be_bytes()[..], &self.to_bytes()].concat()
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != Self::LEN {
            return None;
        }
        Some(PublicKey {
            lms: Lms::from_typecode(u32::from_be_bytes(bytes[0..4].try_into().ok()?))?,
            ots: Lmots::from_typecode(u32::from_be_bytes(bytes[4..8].try_into().ok()?))?,
            id: bytes[8..24].try_into().ok()?,
            root: bytes[24..].try_into().ok()?,
        })
    }
}

/// The whole Merkle tree. Every node in it is public information.
pub struct Tree {
    lms: Lms,
    /// `nodes[r]` for `r` in `1..2^(h+1)`, numbered as in RFC 8554: the root is 1 and
    /// the children of `r` are `2r` and `2r + 1`. Slot 0 is unused.
    nodes: Vec<Hash>,
}

impl Tree {
    /// Derive all `2^h` one-time public keys and hash them into a tree.
    pub fn grow(key: &PrivateKey) -> Tree {
        let leaves = key.lms.leaves() as usize;
        let mut nodes = vec![[0u8; N]; 2 * leaves];
        let workers = thread::available_parallelism().map_or(1, |n| n.get());
        let per_worker = leaves.div_ceil(workers);
        thread::scope(|scope| {
            for (t, part) in nodes[leaves..].chunks_mut(per_worker).enumerate() {
                scope.spawn(move || {
                    for (k, node) in part.iter_mut().enumerate() {
                        let q = (t * per_worker + k) as u32;
                        let public = ots_public(&key.id, q, &key.seed, key.ots);
                        *node = leaf_hash(&key.id, leaves as u32 + q, &public);
                    }
                });
            }
        });
        for r in (1..leaves).rev() {
            nodes[r] = interior_hash(&key.id, r as u32, &nodes[2 * r], &nodes[2 * r + 1]);
        }
        Tree { lms: key.lms, nodes }
    }

    pub fn root(&self) -> &Hash {
        &self.nodes[1]
    }

    pub fn public_key(&self, key: &PrivateKey) -> PublicKey {
        PublicKey { lms: key.lms, ots: key.ots, id: key.id, root: *self.root() }
    }

    /// The siblings on the way from leaf `q` up to the root.
    pub fn path(&self, q: u32) -> Vec<Hash> {
        let node = (self.lms.leaves() + q) as usize;
        (0..self.lms.height()).map(|level| self.nodes[(node >> level) ^ 1]).collect()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.nodes[1..].concat()
    }

    pub fn from_bytes(lms: Lms, bytes: &[u8]) -> Option<Tree> {
        let count = 2 * lms.leaves() as usize;
        if bytes.len() != (count - 1) * N {
            return None;
        }
        let mut nodes = vec![[0u8; N]; count];
        for (node, chunk) in nodes[1..].iter_mut().zip(bytes.chunks_exact(N)) {
            node.copy_from_slice(chunk);
        }
        Some(Tree { lms, nodes })
    }
}

/// An LMS signature (RFC 8554 §5.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    /// Which leaf signed. Each leaf may do this once.
    pub q: u32,
    pub ots: Lmots,
    pub c: Hash,
    /// One position on each of the `p` chains, concatenated.
    pub y: Vec<u8>,
    pub lms: Lms,
    pub path: Vec<Hash>,
}

impl Signature {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + N + self.y.len() + N * self.path.len());
        out.extend(self.q.to_be_bytes());
        out.extend(self.ots.typecode().to_be_bytes());
        out.extend(self.c);
        out.extend(&self.y);
        out.extend(self.lms.typecode().to_be_bytes());
        for node in &self.path {
            out.extend(node);
        }
        out
    }

    /// As a one-level HSS signature: no intermediate keys, then this.
    pub fn to_hss_bytes(&self) -> Vec<u8> {
        [&0u32.to_be_bytes()[..], &self.to_bytes()].concat()
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let u32_at = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        let q = u32_at(0)?;
        let ots = Lmots::from_typecode(u32_at(4)?)?;
        let y_end = 8 + N + N * ots.p();
        let c = bytes.get(8..8 + N)?.try_into().ok()?;
        let y = bytes.get(8 + N..y_end)?.to_vec();
        let lms = Lms::from_typecode(u32_at(y_end)?)?;
        let path_bytes = bytes.get(y_end + 4..)?;
        if path_bytes.len() != N * lms.height() {
            return None;
        }
        let path = path_bytes.chunks_exact(N).map(|n| n.try_into().unwrap()).collect();
        Some(Signature { q, ots, c, y, lms, path })
    }
}

/// Sign `message` with leaf `q`.
///
/// Calling this twice with the same `q` and different messages hands the world
/// enough of that leaf's chains to start signing for itself.
pub fn sign(key: &PrivateKey, tree: &Tree, q: u32, message: &[u8]) -> Signature {
    assert!(q < key.lms.leaves(), "leaf {q} does not exist");
    let c = secret(&key.id, q, D_RAND, &key.seed);
    let d = digits(&message_hash(&key.id, q, &c, message), key.ots);
    let mut y = Vec::with_capacity(N * key.ots.p());
    for (i, &stop) in d.iter().enumerate() {
        let x = secret(&key.id, q, i as u16, &key.seed);
        y.extend(chain(&key.id, q, i, &x, 0, stop));
    }
    Signature { q, ots: key.ots, c, y, lms: key.lms, path: tree.path(q) }
}

/// Check a signature (RFC 8554 Algorithm 6).
///
/// A verifier sees one signature at a time. It has no way to know whether the same
/// leaf has signed something else.
pub fn verify(public: &PublicKey, message: &[u8], sig: &Signature) -> bool {
    if sig.ots != public.ots
        || sig.lms != public.lms
        || sig.q >= public.lms.leaves()
        || sig.y.len() != N * public.ots.p()
        || sig.path.len() != public.lms.height()
    {
        return false;
    }
    let id = &public.id;
    let candidate = ots_candidate(id, sig.q, sig.ots, &sig.c, &sig.y, message);
    let mut node = public.lms.leaves() + sig.q;
    let mut tmp = leaf_hash(id, node, &candidate);
    for sibling in &sig.path {
        tmp = if node & 1 == 1 {
            interior_hash(id, node / 2, sibling, &tmp)
        } else {
            interior_hash(id, node / 2, &tmp, sibling)
        };
        node /= 2;
    }
    tmp == public.root
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(lms: Lms, ots: Lmots) -> PrivateKey {
        PrivateKey { lms, ots, id: [7; 16], seed: [42; N] }
    }

    #[test]
    fn every_parameter_set_signs_and_verifies() {
        for ots in [Lmots::W1, Lmots::W2, Lmots::W4, Lmots::W8] {
            let key = key(Lms::H5, ots);
            let tree = Tree::grow(&key);
            let public = tree.public_key(&key);
            for q in [0, 1, 17, 31] {
                let sig = sign(&key, &tree, q, b"a moment");
                assert!(verify(&public, b"a moment", &sig), "{} leaf {q}", ots.name());
                assert!(!verify(&public, b"another moment", &sig));
                let parsed = Signature::from_bytes(&sig.to_bytes()).unwrap();
                assert_eq!(parsed, sig);
            }
        }
    }

    #[test]
    fn tampering_is_rejected() {
        let key = key(Lms::H5, Lmots::W8);
        let tree = Tree::grow(&key);
        let public = tree.public_key(&key);
        let sig = sign(&key, &tree, 3, b"fed");

        let mut wrong_leaf = sig.clone();
        wrong_leaf.q = 4;
        assert!(!verify(&public, b"fed", &wrong_leaf));

        let mut bytes = sig.to_bytes();
        for at in [8, 8 + N, bytes.len() - 1] {
            bytes[at] ^= 1;
            let bent = Signature::from_bytes(&bytes).unwrap();
            assert!(!verify(&public, b"fed", &bent));
            bytes[at] ^= 1;
        }

        let mut other = public.clone();
        other.id[0] ^= 1;
        assert!(!verify(&other, b"fed", &sig));
    }

    #[test]
    fn malformed_signatures_do_not_parse() {
        let key = key(Lms::H5, Lmots::W8);
        let tree = Tree::grow(&key);
        let bytes = sign(&key, &tree, 0, b"x").to_bytes();
        assert!(Signature::from_bytes(&bytes[..bytes.len() - 1]).is_none());
        assert!(Signature::from_bytes(&[bytes.clone(), vec![0]].concat()).is_none());
        assert!(Signature::from_bytes(&[]).is_none());
        let mut bad_type = bytes;
        bad_type[7] = 9;
        assert!(Signature::from_bytes(&bad_type).is_none());
    }

    #[test]
    fn tree_survives_serialization() {
        let key = key(Lms::H5, Lmots::W8);
        let tree = Tree::grow(&key);
        let again = Tree::from_bytes(Lms::H5, &tree.to_bytes()).unwrap();
        assert_eq!(again.root(), tree.root());
        assert_eq!(again.path(9), tree.path(9));
        assert!(Tree::from_bytes(Lms::H10, &tree.to_bytes()).is_none());
    }

    #[test]
    fn signing_is_deterministic() {
        // The same leaf signing the same message twice reveals nothing new.
        let key = key(Lms::H5, Lmots::W8);
        let tree = Tree::grow(&key);
        assert_eq!(sign(&key, &tree, 5, b"m"), sign(&key, &tree, 5, b"m"));
    }
}
