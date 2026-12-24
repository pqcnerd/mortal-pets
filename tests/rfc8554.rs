//! The test cases from RFC 8554, Appendix F.
//!
//! The RFC's vectors are two-level HSS signatures. An HSS signature is a chain of
//! plain LMS signatures (each level signs the next level's public key, the last
//! signs the message), so walking it exercises LMS verification at every level.

use mortal_pet::lms::{self, Lmots, Lms, PrivateKey, PublicKey, Signature, Tree};

fn vector(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/vectors/{name}.hex", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let hex: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    hex.chunks(2).map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap()).collect()
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// Length of the LMS signature that starts at the front of `bytes`.
fn lms_signature_len(bytes: &[u8]) -> Option<usize> {
    let ots = Lmots::from_typecode(u32_at(bytes, 4))?;
    let before_path = 8 + 32 + 32 * ots.p();
    let tree = Lms::from_typecode(u32_at(bytes, before_path))?;
    Some(before_path + 4 + 32 * tree.height())
}

fn hss_verify(hss_public: &[u8], message: &[u8], hss_sig: &[u8]) -> bool {
    hss_walk(hss_public, message, hss_sig).unwrap_or(false)
}

/// `None` if anything fails to parse, which is as good as a rejection.
fn hss_walk(hss_public: &[u8], message: &[u8], hss_sig: &[u8]) -> Option<bool> {
    let levels = u32_at(hss_public, 0);
    let mut key = PublicKey::from_bytes(&hss_public[4..])?;
    if u32_at(hss_sig, 0) + 1 != levels {
        return Some(false);
    }
    let mut rest = &hss_sig[4..];
    for _ in 1..levels {
        let (sig, tail) = rest.split_at_checked(lms_signature_len(rest)?)?;
        let (next_key, tail) = tail.split_at_checked(PublicKey::LEN)?;
        if !lms::verify(&key, next_key, &Signature::from_bytes(sig)?) {
            return Some(false);
        }
        key = PublicKey::from_bytes(next_key)?;
        rest = tail;
    }
    Some(lms::verify(&key, message, &Signature::from_bytes(rest)?))
}

#[test]
fn test_case_1_verifies() {
    let (public, message, sig) =
        (vector("rfc8554-tc1.pub"), vector("rfc8554-tc1.msg"), vector("rfc8554-tc1.sig"));
    assert!(hss_verify(&public, &message, &sig));
}

#[test]
fn test_case_2_verifies() {
    let (public, message, sig) =
        (vector("rfc8554-tc2.pub"), vector("rfc8554-tc2.msg"), vector("rfc8554-tc2.sig"));
    assert!(hss_verify(&public, &message, &sig));
}

#[test]
fn test_cases_reject_altered_input() {
    let (public, message, sig) =
        (vector("rfc8554-tc1.pub"), vector("rfc8554-tc1.msg"), vector("rfc8554-tc1.sig"));
    let mut wrong = message.clone();
    wrong[0] ^= 1;
    assert!(!hss_verify(&public, &wrong, &sig));
    for at in [8, 100, 1400, sig.len() - 1] {
        let mut bent = sig.clone();
        bent[at] ^= 0x80;
        assert!(!hss_verify(&public, &message, &bent), "flipped byte {at}");
    }
}

/// Test case 2 publishes its seeds, so key generation can be checked too: the
/// trees grown from them must have the roots that appear in the public key and
/// inside the signature.
#[test]
fn test_case_2_key_generation() {
    let secrets = vector("rfc8554-tc2.key");
    let (top, second) = secrets.split_at(48);
    let hss_public = vector("rfc8554-tc2.pub");
    let sig = vector("rfc8554-tc2.sig");

    let top_key = PrivateKey {
        lms: Lms::H10,
        ots: Lmots::W4,
        seed: top[..32].try_into().unwrap(),
        id: top[32..].try_into().unwrap(),
    };
    let top_public = Tree::grow(&top_key).public_key(&top_key);
    assert_eq!(top_public.to_bytes(), &hss_public[4..]);

    let second_key = PrivateKey {
        lms: Lms::H5,
        ots: Lmots::W8,
        seed: second[..32].try_into().unwrap(),
        id: second[32..].try_into().unwrap(),
    };
    let second_tree = Tree::grow(&second_key);
    let second_public = second_tree.public_key(&second_key).to_bytes();
    let embedded_at = 4 + lms_signature_len(&sig[4..]).unwrap();
    assert_eq!(second_public, &sig[embedded_at..embedded_at + PublicKey::LEN]);

    // Our own signature from that key, on the RFC's message, with the RFC's leaf.
    let message = vector("rfc8554-tc2.msg");
    let rfc_sig = Signature::from_bytes(&sig[embedded_at + PublicKey::LEN..]).unwrap();
    let ours = lms::sign(&second_key, &second_tree, rfc_sig.q, &message);
    assert_eq!(ours.path, rfc_sig.path);
    assert!(lms::verify(&PublicKey::from_bytes(&second_public).unwrap(), &message, &ours));
}
