//! Random secrets and their hashes. Only the hash is ever stored, so a lookup
//! compares hashes: how long it takes says nothing about the secret.

use anyhow::{anyhow, Result};
use aws_lc_rs::{constant_time, digest, rand};
use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD};

pub(crate) type Hash = [u8; 32];

/// Crockford's base 32, as for the recovery key.
const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_CHARS: usize = 8;

pub(crate) fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    rand::fill(&mut bytes).map_err(|_| anyhow!("The system gave no random bytes"))?;
    Ok(bytes)
}

/// 32 random bytes in base64url: a token, a code or an invite.
pub(crate) fn new_secret() -> Result<String> {
    Ok(BASE64_URL_SAFE_NO_PAD.encode(random::<32>()?))
}

/// 32 random hex digits: a public id.
pub(crate) fn new_id() -> Result<String> {
    Ok(random::<16>()?.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn sha256(data: &[u8]) -> Hash {
    let mut hash = [0; 32];
    hash.copy_from_slice(digest::digest(&digest::SHA256, data).as_ref());
    hash
}

pub(crate) fn same(a: &[u8], b: &[u8]) -> bool {
    constant_time::verify_slices_are_equal(a, b).is_ok()
}

/// The `S256` code challenge of RFC 7636.
pub(crate) fn challenge(verifier: &str) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(sha256(verifier.as_bytes()))
}

/// True for the characters of base64url without padding.
pub(crate) fn is_base64url(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Eight characters that a person types from one screen into another.
pub(crate) fn new_user_code() -> Result<String> {
    // 32 divides 256, so every character is equally likely.
    Ok(random::<CODE_CHARS>()?
        .iter()
        .map(|b| char::from(CODE_ALPHABET[usize::from(b % 32)]))
        .collect())
}

/// `K7QM-2XPD`, the way a person sees it.
pub(crate) fn show_user_code(code: &str) -> String {
    let (first, second) = code.split_at_checked(CODE_CHARS / 2).unwrap_or((code, ""));
    format!("{first}-{second}")
}

/// A typed code: case, spaces and dashes do not matter, and letters that look
/// like digits are read as those.
pub(crate) fn read_user_code(typed: &str) -> Option<String> {
    let code: String = typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        })
        .collect();
    let valid = code.len() == CODE_CHARS && code.bytes().all(|b| CODE_ALPHABET.contains(&b));
    valid.then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_challenge_is_the_one_of_rfc_7636() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn a_typed_code_is_read_as_a_person_writes_it() {
        assert_eq!(read_user_code(" k7qm 2xpd ").as_deref(), Some("K7QM2XPD"));
        assert_eq!(read_user_code("oIl0-0000").as_deref(), Some("01100000"));
        assert_eq!(read_user_code("K7QM-2XP"), None);
        assert_eq!(read_user_code("K7QM-2XPU"), None);
        assert_eq!(read_user_code("K7QM-2XPé"), None);
        let code = new_user_code().expect("code");
        assert_eq!(read_user_code(&show_user_code(&code)), Some(code));
    }
}
