//! Neutrafi Sync v1, as docs/protocol/SYNC.md describes it. The sync server uses
//! only [`wire`]; it has no way to read a document.
//!
//! One sync. The app supplies the files and HTTP:
//!
//! ```no_run
//! use nf_sync::engine::*;
//! use nf_sync::keys::Seed;
//! # fn show_both_sides(_: Preview) -> Choices { todo!() }
//! # fn ask(_: &Question) -> Option<Answer> { todo!() }
//!
//! fn sync(
//!     seed: &Seed,
//!     this: ThisComputer,
//!     saved: Option<SyncState>,
//!     files: &mut dyn LocalStore,
//!     http: &mut dyn Server,
//! ) -> Result<Report, Box<dyn std::error::Error>> {
//!     let mut engine = Engine::new(seed.keys()?, this, saved)?;
//!     let report = loop {
//!         match engine.sync(files, http)? {
//!             Outcome::Synced(report) => break report,
//!             Outcome::FirstContact(preview) => {
//!                 engine.choose(files, show_both_sides(preview))?;
//!             }
//!         }
//!     };
//!     for question in engine.questions().to_vec() {
//!         // The next sync acts on an answer, today or in a week.
//!         if let Some(answer) = ask(&question) {
//!             engine.answer(files, &question.doc, answer)?;
//!         }
//!     }
//!     Ok(report)
//! }
//! ```
//!
//! Letting a new computer in, both sides in one place:
//!
//! ```
//! use nf_sync::join::{Introduction, NewComputer, OtherComputer};
//! use nf_sync::keys::Seed;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let seed = Seed::generate()?;
//! # let account_key_id = seed.keys()?.key_id().to_owned();
//! # let (yes_on_new, yes_on_other) = (true, true);
//! let me = Introduction { name: "MacBook Air".into(), system: "macOS".into() };
//! let (new, request) = NewComputer::ask(me)?;             // POST /v1/joins
//! let (other, answer) = OtherComputer::answer(&request)?; // PUT …/answer
//! let (new, reveal) = new.take_answer(&answer)?;          // PUT …/reveal
//! let other = other.take_reveal(&reveal)?;
//! assert_eq!(new.number(), other.number());               // both show it and ask
//! if yes_on_new && yes_on_other {
//!     let grant = other.person_said_yes(&seed)?;          // PUT …/grant
//!     let seed = new.person_said_yes().take_grant(&grant, &account_key_id)?;
//! #   assert_eq!(seed.keys()?.key_id(), account_key_id);
//! }
//! # Ok(())
//! # }
//! ```

pub mod backup;
pub mod engine;
pub mod envelope;
pub mod join;
pub mod keys;
pub mod payload;
pub mod wire;

/// The system did not supply random numbers, or the library refused a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("Encryption does not work on this computer right now. Restart Neutrafi and try again.")]
pub struct CryptoError;

impl From<aws_lc_rs::error::Unspecified> for CryptoError {
    fn from(_: aws_lc_rs::error::Unspecified) -> Self {
        Self
    }
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N], CryptoError> {
    let mut bytes = [0; N];
    aws_lc_rs::rand::fill(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing to a string cannot fail.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// SHA-256 of the parts, one after the other.
pub(crate) fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    use aws_lc_rs::digest;
    let mut context = digest::Context::new(&digest::SHA256);
    for part in parts {
        context.update(part);
    }
    let mut out = [0; 32];
    out.copy_from_slice(context.finish().as_ref());
    out
}
