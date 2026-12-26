//! Messages between the desktop app and the sync server, SYNC.md section 6.

use serde::{Deserialize, Serialize};

pub const PROTOCOL: &str = "neutrafi.sync";
pub const PROTOCOL_VERSION: u32 = 1;
pub const DISCOVERY_PATH: &str = "/.well-known/neutrafi-sync";
pub const CLIENT_ID: &str = "neutrafi-desktop";
/// Carries the version of the envelope in the body.
pub const VERSION_HEADER: &str = "neutrafi-version";
/// Carries the `key_id` that the client encrypts with.
pub const KEY_HEADER: &str = "neutrafi-key";
/// Largest envelope the server takes.
pub const MAX_ENVELOPE_BYTES: usize = 1024 * 1024;
/// Hex digits of a document id and of a key id.
pub const ID_HEX_CHARS: usize = 32;

/// True for 32 lowercase hex digits, the form of a document id and a key id.
pub fn is_hex_id(text: &str) -> bool {
    text.len() == ID_HEX_CHARS && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Discovery {
    pub protocol: String,
    pub versions: Vec<u32>,
    pub issuer: String,
    pub server_name: String,
    pub server_version: String,
    /// `password`, or the display name of an OpenID provider.
    pub sign_in: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenAnswer {
    pub access_token: String,
    pub token_type: String,
    pub device_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// `password`, or the display name of an OpenID provider.
    pub sign_in: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_name: Option<String>,
    pub key_id: Option<String>,
    pub device_id: String,
    pub used_bytes: u64,
    pub max_bytes: u64,
    pub documents: u64,
    pub max_documents: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimKey {
    pub key_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reset {
    pub old_key_id: String,
    pub key_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Devices {
    pub devices: Vec<Device>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub signed_in_at: u64,
    pub last_seen_at: u64,
    /// The computer that asks.
    pub this: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Documents {
    pub documents: Vec<DocumentEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentEntry {
    pub id: String,
    pub version: u64,
    pub size: u64,
    pub saved_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    pub versions: Vec<VersionEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionEntry {
    pub version: u64,
    pub size: u64,
    pub saved_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewJoin {
    pub request: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinCreated {
    pub id: String,
    pub expires_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joins {
    pub joins: Vec<Join>,
}

/// One request of a new computer and the messages so far, base64url without
/// padding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Join {
    pub id: String,
    /// The computer that reads this list made this request.
    pub mine: bool,
    /// The signed-in computer that asks to be let in, as in [`Device`].
    pub device_id: String,
    pub expires_at: u64,
    pub request: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reveal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinMessage {
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Invalid,
    SignedOut,
    NotFound,
    Version,
    KeyChanged,
    JoinState,
    TooLarge,
    SlowDown,
    Full,
    /// Anything else, such as a code of a newer server.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorAnswer {
    pub error: ErrorDetail,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorDetail {
    pub code: ErrorCode,
    pub message: String,
    /// With `version`: the version that the server has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_read_as_the_specification_writes_them() {
        let text = r#"{"error":{"code":"version","message":"Newer","current":7}}"#;
        let answer: ErrorAnswer = serde_json::from_str(text).expect("error");
        assert_eq!(answer.error.code, ErrorCode::Version);
        assert_eq!(answer.error.current, Some(7));
        assert_eq!(serde_json::to_string(&answer).expect("json"), text);
        let newer = r#"{"error":{"code":"of_a_newer_server","message":"?"}}"#;
        let answer: ErrorAnswer = serde_json::from_str(newer).expect("error");
        assert_eq!(answer.error.code, ErrorCode::Unknown);
    }

    #[test]
    fn ids_are_32_lowercase_hex_digits() {
        assert!(is_hex_id("0123456789abcdef0123456789abcdef"));
        assert!(!is_hex_id("0123456789ABCDEF0123456789abcdef"));
        assert!(!is_hex_id("0123456789abcdef0123456789abcde"));
        assert!(!is_hex_id("../../../../../../../../../etc/a"));
    }
}
