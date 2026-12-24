//! Do other people's verifiers agree?
//!
//! `hbs-lms` is an independent implementation of RFC 8554. It speaks HSS, so
//! signatures are handed to it wrapped as single-level HSS, the same bytes that
//! `mortal-pet export` writes.

mod common;

use common::{THEN, mayfly};
use hbs_lms::Sha256_256;
use mortal_pet::pet::Moment;
use mortal_pet::record::Record;

#[test]
fn an_independent_verifier_accepts_the_pet_and_its_twin() {
    let pet = mayfly("interop");
    let public = pet.birth().unwrap().public.to_hss_bytes();

    pet.live("fed", THEN).unwrap();
    pet.backup(None).unwrap();
    for n in 0..5 {
        pet.live(&format!("cuddled {n}"), THEN + 1 + n).unwrap();
        pet.restore(None).unwrap();
    }

    let record = Record::read(&pet).unwrap();
    for entry in &record.entries {
        let sig = entry.signature().unwrap().to_hss_bytes();
        let message = entry.moment.message();
        assert!(hbs_lms::verify::<Sha256_256>(&message, &sig, &public).is_ok());
        assert!(hbs_lms::verify::<Sha256_256>(b"something else", &sig, &public).is_err());
    }

    // Now a signature made without the private key.
    let (leak, _) = record.weakest().unwrap();
    let lie = Moment { time: THEN + 100, deed: "bit the mail carrier".into() };
    let (forged, _) = leak.grind(&lie.message(), 4, |_| true).unwrap();
    assert!(
        hbs_lms::verify::<Sha256_256>(&lie.message(), &forged.to_hss_bytes(), &public).is_ok(),
        "an independent verifier should be fooled too"
    );
}
