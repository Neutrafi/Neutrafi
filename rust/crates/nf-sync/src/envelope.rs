//! What the server stores for a document, SYNC.md section 2.3.

use crate::keys::Keys;
use crate::wire::{is_hex_id, MAX_ENVELOPE_BYTES};
use crate::{random, CryptoError};
use aws_lc_rs::aead::{Aad, LessSafeKey, Nonce, NONCE_LEN};

const FIRST_BYTE: u8 = 1;
const AAD_DOMAIN: &[u8] = b"neutrafi.sync document v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EnvelopeError {
    #[error("This is too large to sync.")]
    TooLarge,
    #[error("A newer version of Neutrafi saved this. Update Neutrafi to read it.")]
    Newer,
    /// Another key, id or version, or changed bytes. They look the same.
    #[error("The server returned something that this account did not save.")]
    Refused,
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

impl Keys {
    /// Encrypt a document. `version` is the one that it gets with this write.
    pub fn seal(
        &self,
        document_id: &str,
        version: u64,
        payload: &[u8],
    ) -> Result<Vec<u8>, EnvelopeError> {
        let aad = aad(document_id, version)?;
        let mut envelope = vec![FIRST_BYTE];
        envelope.extend(seal_box(&self.documents, &aad, payload)?);
        if envelope.len() > MAX_ENVELOPE_BYTES {
            return Err(EnvelopeError::TooLarge);
        }
        Ok(envelope)
    }

    /// Decrypt what the server gave for `document_id` and `version`.
    pub fn open(
        &self,
        document_id: &str,
        version: u64,
        envelope: &[u8],
    ) -> Result<Vec<u8>, EnvelopeError> {
        if envelope.len() > MAX_ENVELOPE_BYTES {
            return Err(EnvelopeError::TooLarge);
        }
        let aad = aad(document_id, version)?;
        match envelope.split_first() {
            Some((&FIRST_BYTE, sealed)) => {
                open_box(&self.documents, &aad, sealed).ok_or(EnvelopeError::Refused)
            }
            Some((2.., _)) => Err(EnvelopeError::Newer),
            _ => Err(EnvelopeError::Refused),
        }
    }
}

/// Ties an envelope to its document and version, so that the server cannot
/// offer it as another one.
fn aad(document_id: &str, version: u64) -> Result<Vec<u8>, EnvelopeError> {
    if !is_hex_id(document_id) {
        return Err(EnvelopeError::Refused);
    }
    Ok([
        AAD_DOMAIN,
        document_id.as_bytes(),
        version.to_be_bytes().as_ref(),
    ]
    .concat())
}

/// Nonce, AES-256-GCM of the message, tag.
pub(crate) fn seal_box(
    key: &LessSafeKey,
    aad: &[u8],
    message: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let nonce: [u8; NONCE_LEN] = random()?;
    let mut sealed = message.to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(aad),
        &mut sealed,
    )?;
    Ok([nonce.as_ref(), &sealed].concat())
}

pub(crate) fn open_box(key: &LessSafeKey, aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    let (nonce, text) = sealed.split_first_chunk::<NONCE_LEN>()?;
    let mut text = text.to_vec();
    let length = key
        .open_in_place(
            Nonce::assume_unique_for_key(*nonce),
            Aad::from(aad),
            &mut text,
        )
        .ok()?
        .len();
    text.truncate(length);
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::Seed;

    const ID: &str = "0123456789abcdef0123456789abcdef";
    const OTHER_ID: &str = "0123456789abcdef0123456789abcde0";

    fn keys() -> Keys {
        Seed::generate().expect("seed").keys().expect("keys")
    }

    #[test]
    fn opens_what_it_sealed_and_hides_it() {
        let keys = keys();
        let envelope = keys.seal(ID, 7, b"Studio room").expect("seal");
        assert_eq!(keys.open(ID, 7, &envelope).expect("open"), b"Studio room");
        assert_eq!(envelope.len(), 1 + 12 + 11 + 16);
        assert!(!envelope.windows(6).any(|part| part == b"Studio"));
        // The same content looks different each time.
        assert_ne!(envelope, keys.seal(ID, 7, b"Studio room").expect("seal"));
    }

    #[test]
    fn a_server_cannot_swap_documents_or_offer_an_old_version_as_new() {
        let keys = keys();
        let old = keys.seal(ID, 7, b"old").expect("seal");
        assert_eq!(keys.open(OTHER_ID, 7, &old), Err(EnvelopeError::Refused));
        assert_eq!(keys.open(ID, 8, &old), Err(EnvelopeError::Refused));
        assert_eq!(keys.open("../7", 7, &old), Err(EnvelopeError::Refused));
    }

    #[test]
    fn every_changed_byte_and_every_other_length_is_refused() {
        let keys = keys();
        let envelope = keys.seal(ID, 1, b"{}").expect("seal");
        for index in 0..envelope.len() {
            let mut changed = envelope.clone();
            changed[index] ^= 1;
            assert_eq!(keys.open(ID, 1, &changed), Err(EnvelopeError::Refused));
            assert_eq!(
                keys.open(ID, 1, &envelope[..index]),
                Err(EnvelopeError::Refused)
            );
        }
        let longer = [envelope.as_slice(), &[0]].concat();
        assert_eq!(keys.open(ID, 1, &longer), Err(EnvelopeError::Refused));
    }

    #[test]
    fn another_key_opens_nothing() {
        let envelope = keys().seal(ID, 1, b"{}").expect("seal");
        assert_eq!(keys().open(ID, 1, &envelope), Err(EnvelopeError::Refused));
    }

    #[test]
    fn a_later_envelope_format_asks_for_an_update() {
        let keys = keys();
        let mut envelope = keys.seal(ID, 1, b"{}").expect("seal");
        envelope[0] = 2;
        assert_eq!(keys.open(ID, 1, &envelope), Err(EnvelopeError::Newer));
    }

    #[test]
    fn the_size_limit_counts_the_whole_envelope() {
        let keys = keys();
        let largest = vec![b' '; MAX_ENVELOPE_BYTES - 29];
        let envelope = keys.seal(ID, 1, &largest).expect("seal");
        assert_eq!(envelope.len(), MAX_ENVELOPE_BYTES);
        assert_eq!(keys.open(ID, 1, &envelope).expect("open"), largest);
        let larger = vec![b' '; MAX_ENVELOPE_BYTES - 28];
        assert_eq!(keys.seal(ID, 1, &larger), Err(EnvelopeError::TooLarge));
        let huge = vec![1; MAX_ENVELOPE_BYTES + 1];
        assert_eq!(keys.open(ID, 1, &huge), Err(EnvelopeError::TooLarge));
    }
}
