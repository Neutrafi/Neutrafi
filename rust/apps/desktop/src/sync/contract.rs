//! What the app and the UI exchange. rust/ui/src/lib/syncApi.ts has the same
//! types and says what each of them means.

pub(crate) use super::store::Holding;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncState {
    pub(crate) phase: SyncPhase,
    pub(crate) account: Option<SyncAccount>,
    pub(crate) computers: Vec<SyncComputer>,
    pub(crate) here: Holding,
    pub(crate) unsynced: usize,
    pub(crate) your_sound: bool,
    pub(crate) app_settings: bool,
    pub(crate) recovery_key_saved: bool,
    pub(crate) join_requests: Vec<JoinRequest>,
    pub(crate) questions: Vec<SyncQuestion>,
    pub(crate) notices: Vec<SyncNotice>,
}

impl SyncState {
    pub(crate) fn off(here: Holding) -> Self {
        Self {
            phase: SyncPhase::Off,
            account: None,
            computers: Vec::new(),
            here,
            unsynced: 0,
            your_sound: true,
            app_settings: true,
            recovery_key_saved: false,
            join_requests: Vec::new(),
            questions: Vec::new(),
            notices: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum SyncPhase {
    Off,
    SigningIn {
        server_name: String,
        address: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        ended: Option<SignInEnd>,
    },
    Locked {
        join: Option<JoinHere>,
    },
    FirstContact {
        preview: FirstContact,
    },
    On {
        status: SyncStatus,
    },
}

/// Why a sign-in is over without a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SignInEnd {
    TimedOut,
    Refused,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(
    tag = "step",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum JoinHere {
    Waiting { ends_at_ms: u64 },
    Compare { number: String, ends_at_ms: u64 },
    Confirmed { number: String, ends_at_ms: u64 },
    Ended { reason: JoinEnd },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum JoinEnd {
    TimedOut,
    Refused,
    NotTheSame,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FirstContact {
    pub(crate) account: Holding,
    pub(crate) here: Holding,
    pub(crate) settings_from: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum SyncStatus {
    UpToDate {
        synced_at_ms: u64,
    },
    Syncing {
        done: usize,
        total: usize,
    },
    Offline {
        waiting: usize,
        synced_at_ms: Option<u64>,
    },
    ServerUnreachable {
        synced_at_ms: Option<u64>,
    },
    SignedOut,
    KeyChanged,
    Full,
    SomeFailed {
        failed: Vec<FailedItem>,
        synced_at_ms: u64,
    },
    NeedsUpdate {
        saved_by: Vec<String>,
        synced_at_ms: u64,
    },
    WaitingForMeasurement,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FailedItem {
    pub(crate) kind: nf_sync::payload::Kind,
    pub(crate) name: String,
    /// One plain sentence.
    pub(crate) reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncComputer {
    pub(crate) id: String,
    pub(crate) name: Option<String>,
    /// `mac`, `win` or `linux`
    pub(crate) platform: Option<&'static str>,
    pub(crate) this: bool,
    pub(crate) last_seen_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncAccount {
    pub(crate) server_name: String,
    pub(crate) address: String,
    pub(crate) sign_in: String,
    pub(crate) account_name: Option<String>,
    pub(crate) used_bytes: u64,
    pub(crate) max_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "step",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum JoinRequest {
    Asked {
        id: String,
        computer_id: String,
    },
    Compare {
        id: String,
        number: String,
        name: String,
        platform: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum SyncQuestion {
    DeletedInUse {
        id: String,
        name: String,
        deleted_by: String,
        outputs: Vec<String>,
    },
    LargeDeletion {
        id: String,
        count: usize,
        here: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum KeepOrDelete {
    Keep,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum SyncNotice {
    KeptBoth {
        id: String,
        item_kind: nf_sync::payload::Kind,
        name: String,
        copy_name: String,
    },
    ChangedWhilePlaying {
        id: String,
        name: String,
        changed_by: String,
        can_go_back: bool,
    },
    OutputOffer {
        id: String,
        output_name: String,
        from: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerInfo {
    pub(crate) address: String,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) sign_in: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeletedItem {
    pub(crate) id: String,
    pub(crate) kind: nf_sync::payload::Kind,
    pub(crate) name: String,
    pub(crate) deleted_by: String,
    pub(crate) deleted_at_ms: u64,
}

/// The sounds of other computers for one output of this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OutputOffer {
    pub(crate) output_id: String,
    pub(crate) output_name: String,
    /// The one with the same name comes first, if there is one.
    pub(crate) offers: Vec<SoundOffer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SoundOffer {
    pub(crate) id: String,
    pub(crate) computer: String,
    pub(crate) output_name: String,
    pub(crate) same_name: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TakeSound {
    pub(crate) output_id: String,
    pub(crate) offer_id: String,
}
