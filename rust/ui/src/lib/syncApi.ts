/**
 * Sync and the backup file: the commands and the state of the desktop app.
 * docs/protocol/SYNC.md says what happens between the app and the server.
 *
 * The app decides everything and publishes one state. The UI shows it and sends
 * the answers of the person; it keeps no copy of its own. When sync changes a
 * profile, a sound or the settings, the app also emits the events that a change
 * by hand emits, so open pages follow; a change of the EQ library emits
 * `profile://changed` too.
 */
import { call } from './api'

/** Emitted with a new `SyncState` whenever something in it changes. */
export const SYNC_EVENT = 'sync:changed'

/** Where this computer stands with its account. */
export type SyncPhase =
  | { kind: 'off' }
  /** The browser is open for the sign-in. It ends by itself after 10 minutes. */
  | {
      kind: 'signing_in'
      serverName: string
      address: string
      /**
       * Set when the sign-in is over without a result, so the page can say why:
       * no answer in 10 minutes, refused in the browser, or anything else.
       * `syncCancelSignIn` leaves it, `syncSignIn` with the address tries again.
       */
      ended?: 'timed_out' | 'refused' | 'failed'
    }
  /** Signed in, but this computer does not have the key yet. */
  | { kind: 'locked'; join: JoinHere | null }
  /** The account holds something and meets this computer for the first time. */
  | { kind: 'first_contact'; preview: FirstContact }
  | { kind: 'on'; status: SyncStatus }

/** This computer asks to be let in. Null until it has asked. */
export type JoinHere =
  | { step: 'waiting'; endsAtMs: number }
  /** Another computer answered. Six digits, compared by the person. */
  | { step: 'compare'; number: string; endsAtMs: number }
  /** The person said yes here; the other computer has not yet. */
  | { step: 'confirmed'; number: string; endsAtMs: number }
  | { step: 'ended'; reason: 'timed_out' | 'refused' | 'not_the_same' }

export interface Holding {
  profiles: number
  eqs: number
  microphones: number
}

interface FirstContact {
  account: Holding
  here: Holding
  /** The computer whose app settings the account holds; null without any. */
  settingsFrom: string | null
}

export type SyncStatus =
  | { kind: 'up_to_date'; syncedAtMs: number }
  | { kind: 'syncing'; done: number; total: number }
  | { kind: 'offline'; waiting: number; syncedAtMs: number | null }
  | { kind: 'server_unreachable'; syncedAtMs: number | null }
  /** The server does not know this computer any more. */
  | { kind: 'signed_out' }
  /**
   * The account was started anew on another computer. `syncJoinAsk` asks to be
   * let in again, and the phase goes to `locked`.
   */
  | { kind: 'key_changed' }
  | { kind: 'full' }
  /** Some documents could not sync; the rest is up to date. */
  | { kind: 'some_failed'; failed: FailedItem[]; syncedAtMs: number }
  /** A newer Neutrafi saved documents that this one cannot read. */
  | { kind: 'needs_update'; savedBy: string[]; syncedAtMs: number }
  /** A measurement or a test runs; changes wait until it ends. */
  | { kind: 'waiting_for_measurement' }

export type SyncItemKind = 'profile' | 'eq' | 'microphone' | 'settings' | 'computer'

export interface FailedItem {
  kind: SyncItemKind
  name: string
  /** One plain sentence. */
  reason: string
}

export interface SyncComputer {
  /** Id of the sign-in, for `syncSignOutComputer`. */
  id: string
  /** Null while its name is not known yet. */
  name: string | null
  platform: 'mac' | 'win' | 'linux' | null
  this: boolean
  lastSeenAtMs: number
}

export interface SyncAccount {
  serverName: string
  address: string
  /** `password`, or the name of the provider, for example `Google`. */
  signIn: string
  accountName: string | null
  usedBytes: number
  maxBytes: number
}

/** Another computer asks to be let in. */
export type JoinRequest =
  /**
   * `computerId`: the computer that asks. When the person says that it is not
   * theirs, `syncSignOutComputer` signs it out and ends its request.
   */
  | { id: string; step: 'asked'; computerId: string }
  | { id: string; step: 'compare'; number: string; name: string; platform: string }

/** Something the person decides. It waits, also across a restart. */
export type SyncQuestion =
  /** Answers: `keep`, `delete`. */
  | { id: string; kind: 'deleted_in_use'; name: string; deletedBy: string; outputs: string[] }
  /** Answers: `delete`, `keep`. `here`: they would go from this computer. */
  | { id: string; kind: 'large_deletion'; count: number; here: boolean }

/** Something that happened. It stays until the person closes it. */
export type SyncNotice =
  | { id: string; kind: 'kept_both'; itemKind: SyncItemKind; name: string; copyName: string }
  /** `canGoBack`: `syncGoBack(id)` brings the previous version back. */
  | {
      id: string
      kind: 'changed_while_playing'
      name: string
      changedBy: string
      canGoBack: boolean
    }
  /** An output is here now, and another computer has a sound for that name. */
  | { id: string; kind: 'output_offer'; outputName: string; from: string }

export interface SyncState {
  phase: SyncPhase
  account: SyncAccount | null
  computers: SyncComputer[]
  here: Holding
  /** Changes on this computer that the account does not have yet. */
  unsynced: number
  /** What syncs on this computer. */
  yourSound: boolean
  appSettings: boolean
  /** False until the person saved or copied the recovery key on this computer. */
  recoveryKeySaved: boolean
  joinRequests: JoinRequest[]
  questions: SyncQuestion[]
  notices: SyncNotice[]
}

export const syncState = () => call<SyncState>('sync_state')

// --- Signing in ---

export interface ServerInfo {
  /** Complete address, with `https://`. */
  address: string
  name: string
  version: string
  signIn: string[]
}

/**
 * Error codes: `sync.address` (not an address, or http), `sync.no_answer`,
 * `sync.certificate`, `sync.not_a_sync_server`, `sync.other_version`.
 */
export const syncCheckServer = (address: string) =>
  call<ServerInfo>('sync_check_server', { address })

/** Opens the browser. The state goes to `signing_in` and on by itself. */
export const syncSignIn = (address: string) => call<void>('sync_sign_in', { address })
export const syncOpenBrowserAgain = () => call<void>('sync_open_browser_again')
export const syncCancelSignIn = () => call<void>('sync_cancel_sign_in')

/** Everything stays on this computer and in the account. */
export const syncSignOut = () => call<void>('sync_sign_out')
export const syncSignOutComputer = (id: string) => call<void>('sync_sign_out_computer', { id })
/** Deletes the account on the server. Every computer keeps what it has. */
export const syncDeleteAccount = () => call<void>('sync_delete_account')

// --- The key ---

/** Asks the other computers. Called when the page that waits for them opens. */
export const syncJoinAsk = () => call<void>('sync_join_ask')
export const syncJoinAnswer = (same: boolean) => call<void>('sync_join_answer', { same })
/** Error codes: `sync.key_incomplete`, `sync.key_wrong`, `sync.key_other_account`. */
export const syncUseRecoveryKey = (key: string) => call<void>('sync_use_recovery_key', { key })
/** Empties the account and starts with a new key and the data of this computer. */
export const syncStartNew = () => call<void>('sync_start_new')

/** Take the request of another computer: both show the number then. */
export const syncRequestLook = (id: string) => call<void>('sync_request_look', { id })
export const syncRequestAnswer = (id: string, same: boolean) =>
  call<void>('sync_request_answer', { id, same })

/** Seven groups of four characters. Never kept in the UI after the page closes. */
export const syncRecoveryKey = () => call<string>('sync_recovery_key')
/** Opens a save dialog. False when the person cancelled it. A saved file sets `recoveryKeySaved`. */
export const syncSaveRecoveryKey = () => call<boolean>('sync_save_recovery_key')
/** The person copied the key or wrote it down. */
export const syncRecoveryKeySaved = () => call<void>('sync_recovery_key_saved')

// --- Every day ---

/**
 * `appSettings`: take those of the account, else they do not sync here. It resolves when both sides
 * are together: the page asks for `syncOutputOffers` right after it.
 */
export const syncFirstContact = (appSettings: boolean) =>
  call<void>('sync_first_contact', { appSettings })
export const syncNow = () => call<void>('sync_now')
export const syncSetKinds = (yourSound: boolean, appSettings: boolean) =>
  call<void>('sync_set_kinds', { yourSound, appSettings })
export const syncAnswer = (id: string, answer: 'keep' | 'delete') =>
  call<void>('sync_answer', { id, answer })
export const syncCloseNotice = (id: string) => call<void>('sync_close_notice', { id })
export const syncGoBack = (id: string) => call<void>('sync_go_back', { id })

export interface DeletedItem {
  id: string
  kind: SyncItemKind
  name: string
  deletedBy: string
  deletedAtMs: number
}

export const syncDeleted = () => call<DeletedItem[]>('sync_deleted')
export const syncRestoreDeleted = (id: string) => call<void>('sync_restore_deleted', { id })

/** Sounds that other computers set up, for one output of this computer. */
export interface OutputOffer {
  outputId: string
  outputName: string
  /** The one with the same name comes first, if there is one. */
  offers: { id: string; computer: string; outputName: string; sameName: boolean }[]
}

/** After `backupRestore` it also holds the sounds of the outputs in that file. */
export const syncOutputOffers = () => call<OutputOffer[]>('sync_output_offers')
/**
 * Takes correction, target and EQ. The volume stays as it is. An EQ that is not
 * saved yet goes to the EQ library first, so none is lost.
 */
export const syncTakeOutputSounds = (take: { outputId: string; offerId: string }[]) =>
  call<void>('sync_take_output_sounds', { take })

// --- Backup file ---

export interface BackupPreview {
  fileName: string
  computer: string
  createdAtMs: number
  sound: Holding & { outputs: number }
  /** False when the file has no app settings. */
  appSettings: boolean
  /** The file comes from another system, so its shortcuts and app lists stay out. */
  otherSystem: boolean
}

/** One sentence in `missing` for each damaged file that is not in the backup. */
export interface SavedBackup {
  path: string
  missing: string[]
}

/** Opens a save dialog. Null when the person cancelled it. */
export const backupSave = () => call<SavedBackup | null>('backup_save')
/**
 * Opens a file dialog, or reads `path` from a dropped file. Null when the person
 * cancelled it. Error codes: `backup.not_a_backup`, `backup.newer`, `backup.damaged`.
 */
export const backupOpen = (path?: string) => call<BackupPreview | null>('backup_open', { path })
/**
 * The same for a file dropped on the window. The page gets its bytes and never
 * its path, because Tauri's own drop handler is off for the other drop zones.
 */
export const backupOpenDropped = (fileName: string, data: Uint8Array) =>
  call<BackupPreview>('backup_open_dropped', { fileName, data })
/** What came in, and one sentence for each thing that stayed out. */
export type Restored = Holding & { problems: string[] }

/**
 * Restores the file opened last. Nothing here is replaced or renamed. The app
 * saves a backup of this computer first.
 */
export const backupRestore = (yourSound: boolean, appSettings: boolean) =>
  call<Restored>('backup_restore', { yourSound, appSettings })
