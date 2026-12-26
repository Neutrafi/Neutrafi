import { resolvePlatform } from '../platform'
import { ensureStore } from './outputsState'
import type { SyncComputer, SyncNotice, SyncState, SyncStatus } from '../syncApi'

const MINUTE = 60_000
const DAY = 24 * 60 * MINUTE

/** This computer and the other one, so the names fit the system of the preview. */
export function mockSyncComputers(): { here: SyncComputer; other: SyncComputer } {
  const now = Date.now()
  const mac = { id: 'mac', name: 'MacBook Air', platform: 'mac' as const }
  const pc = { id: 'pc', name: 'Studio PC', platform: 'linux' as const }
  const win = { id: 'win', name: 'Living room PC', platform: 'win' as const }
  const platform = resolvePlatform()
  const here = platform === 'mac' ? mac : platform === 'win' ? win : pc
  const other = platform === 'mac' ? pc : mac
  return {
    here: { ...here, this: true, lastSeenAtMs: now },
    other: { ...other, this: false, lastSeenAtMs: now - 2 * MINUTE },
  }
}

const OTHER = () => mockSyncComputers().other.name ?? ''

const OFF = (): SyncState => ({
  phase: { kind: 'off' },
  account: null,
  computers: [],
  here: { profiles: 1, eqs: 0, microphones: 0 },
  unsynced: 0,
  yourSound: true,
  appSettings: true,
  recoveryKeySaved: false,
  joinRequests: [],
  questions: [],
  notices: [],
})

const account = () => ({
  serverName: 'Mira’s server',
  address: 'https://sync.mira.home',
  signIn: 'password',
  accountName: 'mira',
  usedBytes: 314_573,
  maxBytes: 10 * 1024 * 1024,
})

const ON = (status: SyncStatus = { kind: 'up_to_date', syncedAtMs: Date.now() }): SyncState => {
  const { here, other } = mockSyncComputers()
  return {
    ...OFF(),
    phase: { kind: 'on', status },
    account: account(),
    computers: [here, other],
    here: { profiles: 4, eqs: 6, microphones: 1 },
    recoveryKeySaved: true,
  }
}

const signedIn = (phase: SyncState['phase']): SyncState => ({ ...OFF(), account: account(), phase })

const signingIn = (ended?: 'timed_out' | 'refused' | 'failed'): SyncState => ({
  ...OFF(),
  phase: { kind: 'signing_in', ...account(), ended },
})

const LONG =
  'Living room with the big windows and the two old speakers from my grandfather, second attempt'

const keptBoth = (): SyncNotice => ({
  id: 'kept-both',
  kind: 'kept_both',
  itemKind: 'profile',
  name: 'Studio room',
  copyName: `Studio room (from ${OTHER()})`,
})

const changedPlaying = (): SyncNotice => ({
  id: 'changed-playing',
  kind: 'changed_while_playing',
  name: 'Studio room',
  changedBy: OTHER(),
  canGoBack: true,
})

/** The preview names it after the system. */
const builtInOutput = () => ensureStore().devices.find(({ id }) => id === 'out-builtin')?.name ?? ''

const outputOffer = (): SyncNotice => ({
  id: 'output-offer',
  kind: 'output_offer',
  outputName: builtInOutput(),
  from: OTHER(),
})

const endsAtMs = () => Date.now() + 10 * MINUTE

/** What the account of the preview holds when it meets this computer. */
export const firstContact = (settingsFrom: string | null = OTHER()): SyncState['phase'] => ({
  kind: 'first_contact',
  preview: {
    account: { profiles: 4, eqs: 6, microphones: 1 },
    here: { profiles: 1, eqs: 0, microphones: 0 },
    settingsFrom,
  },
})

/**
 * Every state of sync, opened with `?mockSync=<name>` in the browser preview.
 * `off` signs in to an empty account, `second` to one that is in use already.
 */
export const SYNC_STATES = {
  off: OFF,
  second: OFF,
  browser: () => signingIn(),
  'browser-timed-out': () => signingIn('timed_out'),
  'browser-refused': () => signingIn('refused'),
  'browser-failed': () => signingIn('failed'),
  locked: () => signedIn({ kind: 'locked', join: { step: 'waiting', endsAtMs: endsAtMs() } }),
  compare: () =>
    signedIn({
      kind: 'locked',
      join: { step: 'compare', number: '482913', endsAtMs: endsAtMs() },
    }),
  confirmed: () =>
    signedIn({
      kind: 'locked',
      join: { step: 'confirmed', number: '482913', endsAtMs: endsAtMs() },
    }),
  'ended-timed-out': () =>
    signedIn({ kind: 'locked', join: { step: 'ended', reason: 'timed_out' } }),
  'ended-refused': () => signedIn({ kind: 'locked', join: { step: 'ended', reason: 'refused' } }),
  'ended-not-same': () =>
    signedIn({ kind: 'locked', join: { step: 'ended', reason: 'not_the_same' } }),
  'first-contact': () => signedIn(firstContact()),
  on: () => ON(),
  'on-one': () => {
    const on = ON()
    return { ...on, computers: on.computers.slice(0, 1) }
  },
  'key-not-saved': () => ({ ...ON(), recoveryKeySaved: false }),
  unsynced: () => ({ ...ON(), unsynced: 2 }),
  syncing: () => ON({ kind: 'syncing', done: 3, total: 12 }),
  offline: () => ({
    ...ON({ kind: 'offline', waiting: 3, syncedAtMs: Date.now() - 47 * MINUTE }),
    unsynced: 3,
  }),
  unreachable: () => ON({ kind: 'server_unreachable', syncedAtMs: Date.now() - 12 * MINUTE }),
  'signed-out': () => ON({ kind: 'signed_out' }),
  'key-changed': () => ON({ kind: 'key_changed' }),
  full: () => ({
    ...ON({ kind: 'full' }),
    account: { ...account(), usedBytes: 10 * 1024 * 1024 - 4000 },
  }),
  failed: () =>
    ON({
      kind: 'some_failed',
      syncedAtMs: Date.now(),
      failed: [{ kind: 'eq', name: 'Night car', reason: 'It is damaged on this computer.' }],
    }),
  'failed-many': () =>
    ON({
      kind: 'some_failed',
      syncedAtMs: Date.now(),
      failed: [
        { kind: 'eq', name: 'Night car', reason: 'It is damaged on this computer.' },
        { kind: 'profile', name: LONG, reason: 'It is too large to sync.' },
        { kind: 'microphone', name: 'umik-1.txt', reason: 'It is damaged on this computer.' },
      ],
    }),
  update: () =>
    ON({ kind: 'needs_update', savedBy: [OTHER()], syncedAtMs: Date.now() - 3 * MINUTE }),
  measuring: () => ON({ kind: 'waiting_for_measurement' }),
  paused: () => ({ ...ON(), yourSound: false }),
  'settings-off': () => ({ ...ON(), appSettings: false }),
  'join-request': () => ({
    ...ON(),
    joinRequests: [{ id: 'join-1', step: 'asked', computerId: 'new' }],
  }),
  'join-compare': () => ({
    ...ON(),
    joinRequests: [
      { id: 'join-1', step: 'compare', number: '482913', name: 'Kitchen Mac', platform: 'mac' },
    ],
  }),
  'deleted-in-use': () => ({
    ...ON(),
    questions: [
      {
        id: 'question-1',
        kind: 'deleted_in_use',
        name: 'Studio room',
        deletedBy: OTHER(),
        outputs: ['Main Output'],
      },
    ],
  }),
  'large-deletion': () => ({
    ...ON(),
    questions: [{ id: 'question-1', kind: 'large_deletion', count: 23, here: true }],
  }),
  'large-deletion-account': () => ({
    ...ON(),
    questions: [{ id: 'question-1', kind: 'large_deletion', count: 23, here: false }],
  }),
  'kept-both': () => ({ ...ON(), notices: [keptBoth()] }),
  'changed-playing': () => ({ ...ON(), notices: [changedPlaying()] }),
  'output-offer': () => ({ ...ON(), notices: [outputOffer()] }),
  /** Several things at once, so the order shows. */
  many: () => ({
    ...ON({ kind: 'full' }),
    joinRequests: [{ id: 'join-1', step: 'asked', computerId: 'new' }],
    notices: [outputOffer(), keptBoth(), changedPlaying()],
  }),
  'long-names': () => {
    const on = ON()
    return {
      ...on,
      account: { ...account(), serverName: LONG, accountName: LONG },
      computers: on.computers.map((computer) => ({ ...computer, name: LONG })),
      notices: [{ ...keptBoth(), name: LONG, copyName: LONG }],
    }
  },
} satisfies Record<string, () => SyncState>

export type MockSyncState = keyof typeof SYNC_STATES

export const mockDeleted = () => [
  {
    id: 'deleted-1',
    kind: 'profile' as const,
    name: 'Bedroom',
    deletedBy: OTHER(),
    deletedAtMs: Date.now() - 3 * 60 * MINUTE,
  },
  {
    id: 'deleted-2',
    kind: 'eq' as const,
    name: 'Bass test',
    deletedBy: mockSyncComputers().here.name ?? '',
    deletedAtMs: Date.now() - 3 * DAY,
  },
  {
    id: 'deleted-3',
    kind: 'profile' as const,
    name: 'Old headphones',
    deletedBy: OTHER(),
    deletedAtMs: Date.now() - 12 * DAY,
  },
]

export const mockOutputOffers = () => [
  {
    outputId: 'out-main',
    outputName: 'Main Output',
    offers: [
      { id: 'offer-1', computer: OTHER(), outputName: 'Main Output', sameName: true },
      { id: 'offer-2', computer: OTHER(), outputName: 'AirPods Pro', sameName: false },
    ],
  },
  {
    outputId: 'out-builtin',
    outputName: builtInOutput(),
    offers: [
      { id: 'offer-1', computer: OTHER(), outputName: 'Main Output', sameName: false },
      { id: 'offer-2', computer: OTHER(), outputName: 'AirPods Pro', sameName: false },
    ],
  },
]
