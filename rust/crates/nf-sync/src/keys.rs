//! The seed of an account, the keys made from it, and the recovery key,
//! SYNC.md section 2.

use crate::{hex, sha256, CryptoError};
use aws_lc_rs::{aead, constant_time, error::Unspecified, hkdf, hmac, rand};
use zeroize::Zeroizing;

const SALT: &[u8] = b"neutrafi.sync v1";
const RECOVERY_DOMAIN: &[u8] = b"neutrafi.sync recovery key v1";
/// Crockford's base 32.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const SEED_BYTES: usize = 16;
const RECOVERY_CHARS: usize = 28;

/// The secret of an account. Whoever has it can read every document.
///
/// It has no `Debug`, and its memory is wiped when it is dropped. The recovery
/// key is its only text form, also for keeping it on this computer.
pub struct Seed(Zeroizing<[u8; SEED_BYTES]>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RecoveryKeyError {
    #[error("A recovery key has 28 letters and digits. Enter all of them.")]
    Length,
    #[error("This recovery key has a typing mistake. Compare it with your copy.")]
    Mistake,
}

impl Seed {
    /// The seed of a new account, or of a new start.
    pub fn generate() -> Result<Self, CryptoError> {
        let mut seed = Zeroizing::new([0; SEED_BYTES]);
        rand::fill(seed.as_mut())?;
        Ok(Self(seed))
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let mut seed = Zeroizing::new([0; SEED_BYTES]);
        if bytes.len() != SEED_BYTES {
            return None;
        }
        seed.copy_from_slice(bytes);
        Some(Self(seed))
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        self.0.as_ref()
    }

    /// The seed as text, for example `K7QM-2XPD-…`.
    pub fn recovery_key(&self) -> Zeroizing<String> {
        let bits = self.with_check_bits();
        let mut text = Zeroizing::new(String::with_capacity(RECOVERY_CHARS + 6));
        for index in 0..RECOVERY_CHARS {
            if index > 0 && index % 4 == 0 {
                text.push('-');
            }
            let (byte, shift) = position(index);
            let window = u16::from_be_bytes([bits[byte], bits[byte + 1]]);
            text.push(char::from(ALPHABET[usize::from((window >> shift) & 31)]));
        }
        text
    }

    /// Read what a person typed or pasted.
    pub fn from_recovery_key(text: &str) -> Result<Self, RecoveryKeyError> {
        let mut bits = Zeroizing::new([0u8; SEED_BYTES + 2]);
        let mut count = 0;
        for character in text.chars() {
            // Mail and word processors turn a dash into a longer one.
            if character.is_whitespace() || matches!(character, '-' | '\u{2010}'..='\u{2015}') {
                continue;
            }
            let symbol = match character.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            };
            let value = ALPHABET
                .iter()
                .position(|letter| char::from(*letter) == symbol)
                .ok_or(RecoveryKeyError::Mistake)?;
            if count == RECOVERY_CHARS {
                return Err(RecoveryKeyError::Length);
            }
            let (byte, shift) = position(count);
            let [high, low] = ((value as u16) << shift).to_be_bytes();
            bits[byte] |= high;
            bits[byte + 1] |= low;
            count += 1;
        }
        if count != RECOVERY_CHARS {
            return Err(RecoveryKeyError::Length);
        }
        let seed = Self::from_bytes(&bits[..SEED_BYTES]).ok_or(RecoveryKeyError::Length)?;
        constant_time::verify_slices_are_equal(seed.with_check_bits().as_ref(), bits.as_ref())
            .map_err(|_| RecoveryKeyError::Mistake)?;
        Ok(seed)
    }

    /// The seed, 12 check bits and 4 zero bits.
    fn with_check_bits(&self) -> Zeroizing<[u8; SEED_BYTES + 2]> {
        let check = sha256(&[RECOVERY_DOMAIN, self.bytes()]);
        let mut bits = Zeroizing::new([0; SEED_BYTES + 2]);
        bits[..SEED_BYTES].copy_from_slice(self.bytes());
        bits[SEED_BYTES] = check[0];
        bits[SEED_BYTES + 1] = check[1] & 0xf0;
        bits
    }

    /// The keys that the seed gives.
    pub fn keys(&self) -> Result<Keys, CryptoError> {
        let key_id: Zeroizing<[u8; 16]> = derive(SALT, self.bytes(), "key id")?;
        let ids: Zeroizing<[u8; 32]> = derive(SALT, self.bytes(), "document ids")?;
        let documents: Zeroizing<[u8; 32]> = derive(SALT, self.bytes(), "documents")?;
        Ok(Keys {
            key_id: hex(key_id.as_ref()),
            ids: hmac::Key::new(hmac::HMAC_SHA256, ids.as_ref()),
            documents: aes_256_gcm(&documents)?,
        })
    }
}

/// Where the five bits of a recovery key character are: the first of the two
/// bytes that hold them, and how far to shift that pair.
fn position(index: usize) -> (usize, usize) {
    (index * 5 / 8, 11 - index * 5 % 8)
}

/// The keys that the seed gives. They have no `Debug` either; the library wipes
/// their memory.
pub struct Keys {
    key_id: String,
    ids: hmac::Key,
    pub(crate) documents: aead::LessSafeKey,
}

impl Keys {
    /// The public name of the key, for the server.
    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    /// The name under which the server knows a document.
    pub fn document_id(&self, kind: &str, local_id: &str) -> String {
        let mut context = hmac::Context::with_key(&self.ids);
        context.update(kind.as_bytes());
        context.update(&[0]);
        context.update(local_id.as_bytes());
        hex(&context.sign().as_ref()[..16])
    }
}

struct Length(usize);

impl hkdf::KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

/// HKDF-SHA256.
pub(crate) fn derive<const N: usize>(
    salt: &[u8],
    secret: &[u8],
    info: &str,
) -> Result<Zeroizing<[u8; N]>, Unspecified> {
    let mut key = Zeroizing::new([0; N]);
    hkdf::Salt::new(hkdf::HKDF_SHA256, salt)
        .extract(secret)
        .expand(&[info.as_bytes()], Length(N))?
        .fill(key.as_mut())?;
    Ok(key)
}

pub(crate) fn aes_256_gcm(key: &[u8; 32]) -> Result<aead::LessSafeKey, Unspecified> {
    aead::UnboundKey::new(&aead::AES_256_GCM, key).map(aead::LessSafeKey::new)
}

#[cfg(test)]
mod tests;
