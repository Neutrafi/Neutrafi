import { findProfile } from './mockProfiles'
import { mockState } from './mockState'
import { mockError } from './index'
import { editSound } from './sounds'
import { emitMockProfiles, emitMockSync } from './mockEvents'
import {
  firstContact,
  mockDeleted,
  mockOutputOffers,
  mockSyncComputers,
  SYNC_STATES,
  type MockSyncState,
} from './syncStates'
import type { BackupPreview, Holding, JoinHere, SyncState } from '../syncApi'

/** The recovery key of the preview. It opens nothing. */
export const MOCK_RECOVERY_KEY = 'K7QM-2XPD-9R4T-HW3E-6BNA-V8YC-5JZG'
const TEN_MINUTES = 10 * 60_000

let state: SyncState | null = null
/** The account holds something already, so this computer must be let in. */
let accountInUse = false
let beforeSignIn: SyncState | null = null
let deleted = mockDeleted()
/** How long the browser, the other computer and the server take in the preview. */
let wait = 1500
/** A step that was left does not go on by itself. */
let run = 0
let step = () => {}

function current(): SyncState {
  if (!state) {
    const name = new URLSearchParams(window.location.search).get('mockSync') ?? 'off'
    load(Object.hasOwn(SYNC_STATES, name) ? (name as MockSyncState) : 'off')
  }
  return state as SyncState
}

function load(name: MockSyncState): void {
  state = SYNC_STATES[name]()
  accountInUse = name !== 'off'
  beforeSignIn = null
  deleted = mockDeleted()
  run += 1
}

/** Changes the state and tells the page, as the app does. */
export function patchMockSync(patch: Partial<SyncState>): void {
  state = { ...current(), ...patch }
  emitMockSync(structuredClone(state))
}

/** Opens a state by its name, as `?mockSync=` does. */
export function setMockSync(name: MockSyncState): void {
  load(name)
  patchMockSync({})
}

export function setMockSyncWait(ms: number): void {
  wait = ms
}

export function resetSyncMock(): void {
  state = null
  wait = 1500
  run += 1
}

function goTo(phase: SyncState['phase'], patch: Partial<SyncState> = {}): void {
  run += 1
  patchMockSync({ ...patch, phase })
}

function later(work: () => void): void {
  const mine = run
  step = () => {
    if (mine === run) work()
  }
  setTimeout(step, wait)
}

/** Ends the step that waits now, so a test can look at its page for as long as it needs. */
export function endMockSyncStep(): void {
  step()
}

const locked = (join: JoinHere) => goTo({ kind: 'locked', join })

/** Something to see on the other pages: the profiles that came along. */
function addProfile(name: string): void {
  if (mockState.profiles.some((profile) => profile.name === name)) return
  const from = findProfile('studio-room')
  mockState.profiles.push({ ...structuredClone(from), id: `sync-${name}`, name })
  emitMockProfiles()
}

function syncOnce(patch: Partial<SyncState> = {}): void {
  goTo({ kind: 'on', status: { kind: 'syncing', done: 3, total: 11 } }, patch)
  later(() =>
    goTo({ kind: 'on', status: { kind: 'up_to_date', syncedAtMs: Date.now() } }, { unsynced: 0 }),
  )
}

const account = () => SYNC_STATES.on().account
const add = (left: Holding, right: Holding): Holding => ({
  profiles: left.profiles + right.profiles,
  eqs: left.eqs + right.eqs,
  microphones: left.microphones + right.microphones,
})

/** The host in the address chooses the answer, so the preview can show each problem. */
function checkServer(typed: string) {
  let url: URL
  const text = typed.trim()
  try {
    url = new URL(text.includes('://') ? text : `https://${text}`)
  } catch {
    mockError('sync.address', 'This is not an address.')
  }
  const local = ['localhost', '127.0.0.1'].includes(url.hostname)
  if (url.protocol !== 'https:' && !(url.protocol === 'http:' && local))
    mockError('sync.address', 'The address must start with https://.')
  if (url.hostname.startsWith('offline.')) mockError('sync.no_answer', 'No answer.')
  if (url.hostname.startsWith('certificate.'))
    mockError('sync.certificate', 'The certificate is not trusted.')
  if (url.hostname.startsWith('website.'))
    mockError('sync.not_a_sync_server', 'This is not a sync server.')
  if (url.hostname.startsWith('old.'))
    mockError(
      'sync.other_version',
      'This server is version 0.9. Neutrafi needs 1.0. Update the server.',
    )
  return { address: url.origin, name: 'Mira’s server', version: '1.0', signIn: ['password'] }
}

function tryKey(typed: string): void {
  const key = typed.toUpperCase().replaceAll(/[\s-]/g, '')
  if (key.length !== 28) mockError('sync.key_incomplete', 'This key is not complete.')
  // A key that is only A stands for the key of another account.
  if (/^A+$/.test(key)) mockError('sync.key_other_account', 'This key belongs to another account.')
  if (key !== MOCK_RECOVERY_KEY.replaceAll('-', ''))
    mockError('sync.key_wrong', 'This is not a recovery key.')
  goTo(firstContact())
}

const preview = (fileName: string): BackupPreview => ({
  fileName,
  computer: mockSyncComputers().other.name ?? '',
  createdAtMs: Date.now() - 24 * 3_600_000,
  sound: { profiles: 4, eqs: 6, microphones: 1, outputs: 3 },
  appSettings: true,
  otherSystem: true,
})

const BACKUP_NAME = 'neutrafi-backup-2026-12-26.neutrafi-backup'

export const syncCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  sync_state: () => structuredClone(current()),
  sync_check_server: (args) => checkServer(String(args.address)),
  sync_sign_in: () => {
    beforeSignIn ??= current()
    const from = beforeSignIn
    goTo({ kind: 'signing_in', ...SYNC_STATES.browser().account! })
    later(() => {
      beforeSignIn = null
      if (from.phase.kind === 'on') goTo(SYNC_STATES.on().phase, { ...from })
      else if (accountInUse) goTo({ kind: 'locked', join: null }, { account: account() })
      else syncOnce({ account: account(), computers: [mockSyncComputers().here] })
    })
  },
  sync_open_browser_again: () => undefined,
  sync_cancel_sign_in: () => {
    goTo(beforeSignIn?.phase ?? { kind: 'off' })
    beforeSignIn = null
  },
  sync_sign_out: () => goTo({ kind: 'off' }, { ...SYNC_STATES.off(), here: current().here }),
  sync_sign_out_computer: (args) =>
    patchMockSync({
      computers: current().computers.filter(({ id }) => id !== args.id),
      joinRequests: current().joinRequests.filter(
        (request) => request.step !== 'asked' || request.computerId !== args.id,
      ),
    }),
  sync_delete_account: () => {
    accountInUse = false
    goTo({ kind: 'off' }, { ...SYNC_STATES.off(), here: current().here })
  },

  sync_join_ask: () => {
    const endsAtMs = Date.now() + TEN_MINUTES
    locked({ step: 'waiting', endsAtMs })
    later(() => locked({ step: 'compare', number: '482913', endsAtMs }))
  },
  sync_join_answer: (args) => {
    if (args.same !== true) return locked({ step: 'ended', reason: 'not_the_same' })
    locked({ step: 'confirmed', number: '482913', endsAtMs: Date.now() + TEN_MINUTES })
    later(() => goTo(firstContact()))
  },
  sync_use_recovery_key: (args) => tryKey(String(args.key)),
  sync_start_new: () =>
    syncOnce({
      account: account(),
      computers: [mockSyncComputers().here],
      recoveryKeySaved: false,
    }),

  sync_request_look: (args) =>
    patchMockSync({
      joinRequests: current().joinRequests.map((request) =>
        request.id === args.id
          ? { ...SYNC_STATES['join-compare']().joinRequests[0], id: request.id }
          : request,
      ),
    }),
  sync_request_answer: (args) => {
    const { joinRequests, computers } = current()
    patchMockSync({
      joinRequests: joinRequests.filter(({ id }) => id !== args.id),
      computers:
        args.same === true
          ? [
              ...computers,
              {
                id: 'new',
                name: 'Kitchen Mac',
                platform: 'mac',
                this: false,
                lastSeenAtMs: Date.now(),
              },
            ]
          : computers,
    })
  },

  sync_recovery_key: () => MOCK_RECOVERY_KEY,
  sync_save_recovery_key: () => {
    patchMockSync({ recoveryKeySaved: true })
    return true
  },
  sync_recovery_key_saved: () => patchMockSync({ recoveryKeySaved: true }),

  sync_first_contact: (args) => {
    addProfile('Living room')
    const { here, other } = mockSyncComputers()
    syncOnce({
      account: account(),
      computers: [here, other],
      here: { profiles: 5, eqs: 6, microphones: 1 },
      appSettings: args.appSettings === true,
      recoveryKeySaved: true,
    })
  },
  sync_now: () => syncOnce(),
  sync_set_kinds: (args) =>
    patchMockSync({
      yourSound: args.yourSound === true,
      appSettings: args.appSettings === true,
    }),
  sync_answer: (args) =>
    patchMockSync({ questions: current().questions.filter(({ id }) => id !== args.id) }),
  sync_close_notice: (args) =>
    patchMockSync({ notices: current().notices.filter(({ id }) => id !== args.id) }),
  sync_go_back: (args) =>
    patchMockSync({ notices: current().notices.filter(({ id }) => id !== args.id) }),

  sync_deleted: () => structuredClone(deleted),
  sync_restore_deleted: (args) => {
    const item = deleted.find(({ id }) => id === args.id)
    deleted = deleted.filter(({ id }) => id !== args.id)
    if (item?.kind === 'profile') addProfile(item.name)
  },

  sync_output_offers: () => (current().phase.kind === 'on' ? mockOutputOffers() : []),
  sync_take_output_sounds: (args) => {
    for (const { outputId } of args.take as { outputId: string; offerId: string }[])
      editSound(outputId, { correction: 'studio-room' })
    emitMockProfiles()
  },

  backup_save: () => ({ path: `~/Documents/${BACKUP_NAME}`, missing: [] }),
  backup_open: () => preview(BACKUP_NAME),
  backup_open_dropped: (args) => {
    const [first, second] = args.data as Uint8Array
    // Every ZIP file starts with PK.
    if (first !== 0x50 || second !== 0x4b)
      mockError('backup.not_a_backup', 'This is not a Neutrafi backup file.')
    return preview(String(args.fileName))
  },
  backup_restore: (args) => {
    const restored = args.yourSound === true ? preview('').sound : null
    if (!restored) return { profiles: 0, eqs: 0, microphones: 0, problems: [] }
    addProfile('Living room')
    const { profiles, eqs, microphones } = restored
    patchMockSync({ here: add(current().here, restored) })
    return { profiles, eqs, microphones, problems: [] }
  },
}
