//! Mortal Pet: a Tamagotchi whose life is an LMS key.
//!
//! An LMS key (RFC 8554) is a Merkle tree over a fixed number of one-time signing
//! keys. A tree of height 10 has 1,024 of them. Each can sign once, safely. This
//! crate gives such a key a name and a face, and spends one leaf every time the
//! pet is fed, walked or cuddled.
//!
//! * [`lms`] is the signature scheme.
//! * [`pet`] is the key on disk, and the discipline of never reusing a leaf.
//! * [`record`] is the public log of signed moments, as a verifier sees it.
//! * [`forge`] is what a stranger can do once a leaf has been used twice.
//! * [`mood`] and [`render`] turn all of that into a pet.

pub mod forge;
pub mod hex;
pub mod lms;
pub mod mood;
pub mod pet;
pub mod record;
pub mod render;
pub mod term;
