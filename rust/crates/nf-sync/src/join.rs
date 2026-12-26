//! Letting a new computer in, SYNC.md section 5.1.
//!
//! Each step takes the state before it by value, so steps cannot be left out,
//! repeated or done in another order. To end a request, for example after a no,
//! drop the state and delete the request on the server.
//!
//! | New computer | Other computer |
//! |---|---|
//! | [`NewComputer::ask`] | |
//! | | [`OtherComputer::answer`] |
//! | [`NewComputer::take_answer`] | |
//! | | [`OtherComputer::take_reveal`] |
//! | shows [`NewComputerNumber::number`] | shows [`OtherComputerNumber::number`] |
//! | [`NewComputerNumber::person_said_yes`] | [`OtherComputerNumber::person_said_yes`] |
//! | [`NewComputerConfirmed::take_grant`] | |

use crate::envelope::{open_box, seal_box};
use crate::keys::{aes_256_gcm, derive, Seed};
use crate::{random, sha256, CryptoError};
use aws_lc_rs::aead::LessSafeKey;
use aws_lc_rs::agreement::{agree, PrivateKey, UnparsedPublicKey, X25519};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use base64::prelude::{Engine as _, BASE64_URL_SAFE_NO_PAD as BASE64};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// After this time a request ends.
pub const TIME_LIMIT: Duration = Duration::from_secs(10 * 60);
/// The longest message is a reveal. A name takes at most a part of this.
const MAX_MESSAGE_BYTES: usize = 2048;
const MAX_TEXT_CHARS: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum JoinError {
    /// Not as the protocol says: another key, a changed or repeated message, or
    /// a server that put itself in between.
    #[error(
        "The other computer did not answer as expected. Cancel on both computers and start again."
    )]
    Refused,
    #[error("This took too long. Start again.")]
    TimedOut,
    #[error("The other computer uses the key of another account. Check that both are signed in to the same one.")]
    OtherAccount,
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

/// How a new computer introduces itself. Nobody has checked it before the
/// person has compared the numbers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Introduction {
    pub name: String,
    pub system: String,
}

impl Introduction {
    /// A name that the other computer takes: no control characters, not too long
    /// and not empty.
    fn tidy(self) -> Self {
        let tidy = |text: String| {
            let text: String = text
                .chars()
                .filter(|character| !character.is_control())
                .take(MAX_TEXT_CHARS)
                .collect();
            if text.trim().is_empty() {
                "Computer".to_owned()
            } else {
                text
            }
        };
        Self {
            name: tidy(self.name),
            system: tidy(self.system),
        }
    }

    /// What a window can show without looking broken.
    fn is_showable(&self) -> bool {
        [&self.name, &self.system].into_iter().all(|text| {
            !text.trim().is_empty()
                && text.chars().count() <= MAX_TEXT_CHARS
                && !text.chars().any(char::is_control)
        })
    }
}

/// Step 1 on the new computer. It waits for the answer.
pub struct NewComputer {
    private: PrivateKey,
    public: [u8; 32],
    nonce: [u8; 32],
    introduction: Introduction,
    started: Instant,
}

impl NewComputer {
    /// Make a request. The text goes to `POST /v1/joins`.
    pub fn ask(introduction: Introduction) -> Result<(Self, String), JoinError> {
        let private = PrivateKey::generate(&X25519).map_err(CryptoError::from)?;
        Self::ask_with(private, random()?, introduction)
    }

    fn ask_with(
        private: PrivateKey,
        nonce: [u8; 32],
        introduction: Introduction,
    ) -> Result<(Self, String), JoinError> {
        let public = public_key(&private)?;
        let request = [public, commitment(&public, &nonce)].concat();
        let state = Self {
            private,
            public,
            nonce,
            introduction: introduction.tidy(),
            started: Instant::now(),
        };
        Ok((state, BASE64.encode(request)))
    }

    /// Take the `answer`. The text goes to `PUT /v1/joins/{id}/reveal`.
    pub fn take_answer(self, answer: &str) -> Result<(NewComputerNumber, String), JoinError> {
        in_time(self.started)?;
        let (their_public, their_nonce) = two_values(answer)?;
        let transcript = Transcript::new(&[
            &self.public,
            &commitment(&self.public, &self.nonce),
            &their_public,
            &their_nonce,
            &self.nonce,
        ]);
        let keys = transcript.keys(&self.private, &their_public)?;
        let introduction =
            serde_json::to_vec(&self.introduction).map_err(|_| JoinError::Refused)?;
        let sealed = seal_box(&keys.from_new, &transcript.0, &introduction)?;
        let reveal = BASE64.encode([self.nonce.as_ref(), &sealed].concat());
        let state = NewComputerNumber {
            number: transcript.number(),
            transcript,
            from_other: keys.from_other,
            started: self.started,
        };
        Ok((state, reveal))
    }
}

/// Step 3 on the new computer. The person compares the number.
pub struct NewComputerNumber {
    number: String,
    transcript: Transcript,
    from_other: LessSafeKey,
    started: Instant,
}

impl NewComputerNumber {
    /// Six digits for the person to compare.
    pub fn number(&self) -> &str {
        &self.number
    }

    /// Call this only after the person **here** said that the other computer
    /// shows the same number. Without that question the server could answer in
    /// place of the other computer. The grant may be there earlier; it waits.
    pub fn person_said_yes(self) -> NewComputerConfirmed {
        NewComputerConfirmed(self)
    }
}

/// The person said yes on the new computer. It waits for the grant.
pub struct NewComputerConfirmed(NewComputerNumber);

impl NewComputerConfirmed {
    /// Take the `grant`. `key_id` is the one of the account.
    pub fn take_grant(self, grant: &str, key_id: &str) -> Result<Seed, JoinError> {
        in_time(self.0.started)?;
        let grant = decode(grant)?;
        let seed = open_box(&self.0.from_other, &self.0.transcript.0, &grant)
            .map(Zeroizing::new)
            .ok_or(JoinError::Refused)?;
        let seed = Seed::from_bytes(&seed).ok_or(JoinError::Refused)?;
        if seed.keys()?.key_id() != key_id {
            return Err(JoinError::OtherAccount);
        }
        Ok(seed)
    }
}

/// Step 2 on the computer that lets the new one in. It waits for the reveal.
pub struct OtherComputer {
    private: PrivateKey,
    public: [u8; 32],
    nonce: [u8; 32],
    their_public: [u8; 32],
    their_commitment: [u8; 32],
    started: Instant,
}

impl OtherComputer {
    /// Answer a `request`. Call this only after the person chose to look at the
    /// request. The text goes to `PUT /v1/joins/{id}/answer`.
    pub fn answer(request: &str) -> Result<(Self, String), JoinError> {
        let private = PrivateKey::generate(&X25519).map_err(CryptoError::from)?;
        Self::answer_with(private, random()?, request)
    }

    fn answer_with(
        private: PrivateKey,
        nonce: [u8; 32],
        request: &str,
    ) -> Result<(Self, String), JoinError> {
        let (their_public, their_commitment) = two_values(request)?;
        let public = public_key(&private)?;
        let answer = BASE64.encode([public, nonce].concat());
        let state = Self {
            private,
            public,
            nonce,
            their_public,
            their_commitment,
            started: Instant::now(),
        };
        Ok((state, answer))
    }

    /// Take the `reveal`. Fails, and shows no number, if the new computer did
    /// not choose its random value before it saw ours.
    pub fn take_reveal(self, reveal: &str) -> Result<OtherComputerNumber, JoinError> {
        in_time(self.started)?;
        let reveal = decode(reveal)?;
        let (their_nonce, sealed) = reveal.split_first_chunk::<32>().ok_or(JoinError::Refused)?;
        verify_slices_are_equal(
            &commitment(&self.their_public, their_nonce),
            &self.their_commitment,
        )
        .map_err(|_| JoinError::Refused)?;
        let transcript = Transcript::new(&[
            &self.their_public,
            &self.their_commitment,
            &self.public,
            &self.nonce,
            their_nonce,
        ]);
        let keys = transcript.keys(&self.private, &self.their_public)?;
        let introduction: Introduction = open_box(&keys.from_new, &transcript.0, sealed)
            .and_then(|text| serde_json::from_slice(&text).ok())
            .filter(Introduction::is_showable)
            .ok_or(JoinError::Refused)?;
        Ok(OtherComputerNumber {
            number: transcript.number(),
            introduction,
            transcript,
            from_other: keys.from_other,
            started: self.started,
        })
    }
}

/// Step 4 on the other computer. The person compares the number.
pub struct OtherComputerNumber {
    number: String,
    introduction: Introduction,
    transcript: Transcript,
    from_other: LessSafeKey,
    started: Instant,
}

impl OtherComputerNumber {
    /// Six digits for the person to compare.
    pub fn number(&self) -> &str {
        &self.number
    }

    /// Who asks. True only if the numbers are the same.
    pub fn introduction(&self) -> &Introduction {
        &self.introduction
    }

    /// Call this only after the person **here** said that the new computer shows
    /// the same number. The text goes to `PUT /v1/joins/{id}/grant`. It holds
    /// the seed for the new computer.
    pub fn person_said_yes(self, seed: &Seed) -> Result<String, JoinError> {
        in_time(self.started)?;
        let grant = seal_box(&self.from_other, &self.transcript.0, seed.bytes())?;
        Ok(BASE64.encode(grant))
    }
}

/// Every value that both sides saw. A server that changed one gives the two
/// computers different numbers and keys.
struct Transcript([u8; 32]);

struct JoinKeys {
    from_new: LessSafeKey,
    from_other: LessSafeKey,
}

impl Transcript {
    fn new(values: &[&[u8; 32]; 5]) -> Self {
        let mut parts: Vec<&[u8]> = vec![b"neutrafi.sync join v1"];
        parts.extend(values.iter().map(|value| value.as_slice()));
        Self(sha256(&parts))
    }

    fn number(&self) -> String {
        let hash = sha256(&[b"neutrafi.sync check number v1", &self.0]);
        let first = hash
            .iter()
            .take(8)
            .fold(0, |all, byte| all << 8 | u64::from(*byte));
        format!("{:06}", first % 1_000_000)
    }

    fn keys(&self, private: &PrivateKey, public: &[u8; 32]) -> Result<JoinKeys, JoinError> {
        // The library refuses a public key that gives an all-zero secret. With
        // such a key, a server in between would know the secret.
        agree(
            private,
            UnparsedPublicKey::new(&X25519, public),
            JoinError::Refused,
            |secret| {
                let key = |info| -> Result<LessSafeKey, CryptoError> {
                    Ok(aes_256_gcm(&*derive(&self.0, secret, info)?)?)
                };
                Ok(JoinKeys {
                    from_new: key("from the new computer")?,
                    from_other: key("from the other computer")?,
                })
            },
        )
    }
}

fn commitment(public: &[u8; 32], nonce: &[u8; 32]) -> [u8; 32] {
    sha256(&[b"neutrafi.sync commitment v1", public, nonce])
}

fn public_key(private: &PrivateKey) -> Result<[u8; 32], JoinError> {
    let key = private.compute_public_key().map_err(CryptoError::from)?;
    key.as_ref().try_into().map_err(|_| CryptoError.into())
}

fn in_time(started: Instant) -> Result<(), JoinError> {
    if started.elapsed() > TIME_LIMIT {
        return Err(JoinError::TimedOut);
    }
    Ok(())
}

fn decode(message: &str) -> Result<Vec<u8>, JoinError> {
    if message.len() > MAX_MESSAGE_BYTES {
        return Err(JoinError::Refused);
    }
    BASE64.decode(message).map_err(|_| JoinError::Refused)
}

/// A request or an answer: two values of 32 bytes.
fn two_values(message: &str) -> Result<([u8; 32], [u8; 32]), JoinError> {
    let bytes = decode(message)?;
    let (first, rest) = bytes.split_first_chunk().ok_or(JoinError::Refused)?;
    let second = rest.try_into().map_err(|_| JoinError::Refused)?;
    Ok((*first, second))
}

#[cfg(test)]
mod tests;
