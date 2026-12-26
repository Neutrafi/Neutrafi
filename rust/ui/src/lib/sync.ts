/** Words and checks of sync that need no page: what to say, and in which order. */
import { ApiError } from './api'
import { PLATFORMS, type Platform } from './platform'
import { formatAge } from './survey/storage'
import type {
  FailedItem,
  Holding,
  JoinRequest,
  SyncItemKind,
  SyncQuestion,
  SyncState,
} from './syncApi'
import { messageOf } from './utils'

/** How to set up a server of your own. The app opens only this page and those of the project. */
export const SYNC_GUIDE_URL = 'https://neutrafi.com/docs/guide/sync-server'

type SyncNoticeOnly = SyncState['notices'][number]

// British English writes "A, B and C", as the app does.
const AND = new Intl.ListFormat('en-GB', { type: 'conjunction' })
const OR = new Intl.ListFormat('en-GB', { type: 'disjunction' })
export const listNames = (names: string[]) => AND.format(names)
export const listWays = (ways: string[]) => OR.format(ways)

const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`

/** "4 profiles, 6 EQs, 1 microphone file" */
export function holdingLines(holding: Holding): string[] {
  return [
    count(holding.profiles, 'profile'),
    count(holding.eqs, 'EQ'),
    count(holding.microphones, 'microphone file'),
  ]
}

export const holdingText = (holding: Holding) => holdingLines(holding).join(', ')
export const isEmpty = (holding: Holding) =>
  holding.profiles + holding.eqs + holding.microphones === 0

export const outputsText = (outputs: number) => `the sound of ${count(outputs, 'output')}`

const KINDS: Record<SyncItemKind, string> = {
  profile: 'Profile',
  eq: 'EQ',
  microphone: 'Microphone file',
  settings: 'App settings',
  computer: 'Computer',
}
export const kindName = (kind: SyncItemKind) => KINDS[kind]

/** The word for this computer in a sentence. */
export function computerWord(platform: string | undefined): 'Mac' | 'PC' | 'computer' {
  if (platform === 'macos') return 'Mac'
  return platform === 'windows' ? 'PC' : 'computer'
}

/** The platform is text from another computer, so it can be anything. */
export const systemName = (platform: string | null): string | null =>
  PLATFORMS.find(({ id }) => id === (platform as Platform))?.label ?? null

export const megabytes = (bytes: number) => (bytes / (1024 * 1024)).toFixed(1).replace('.0', '')

const hostOf = (address: string): string => {
  const text = address.trim()
  try {
    return new URL(text.includes('://') ? text : `https://${text}`).host
  } catch {
    return text
  }
}

const codeOf = (error: unknown) => (error instanceof ApiError ? error.code : '')

/** What is wrong with the address of a server, and what to do. */
export function addressProblem(error: unknown, address: string): string {
  const host = hostOf(address)
  switch (codeOf(error)) {
    case 'sync.address':
      return 'This is not a server address. One looks like this: https://sync.example.com'
    case 'sync.no_answer':
      return `No answer from ${host}. Is the server running, and is this computer on the right network?`
    case 'sync.certificate':
      return 'This server’s certificate is not trusted by this computer, so the connection would not be safe. Give the server a certificate from Let’s Encrypt, or add your own certificate authority to the system.'
    case 'sync.not_a_sync_server':
      return 'There is a website here, but no Neutrafi sync server.'
    default:
      // `sync.other_version` names both versions, which only the app knows.
      return messageOf(error)
  }
}

export function recoveryKeyProblem(error: unknown): string {
  switch (codeOf(error)) {
    case 'sync.key_incomplete':
      return 'This key is not complete.'
    case 'sync.key_wrong':
      return 'This is not a recovery key. Check it once more.'
    case 'sync.key_other_account':
      return 'This key belongs to another account.'
    default:
      return messageOf(error)
  }
}

export function backupProblem(error: unknown): string {
  switch (codeOf(error)) {
    case 'backup.not_a_backup':
      return 'This is not a Neutrafi backup file.'
    case 'backup.newer':
      return 'This file comes from a newer version. Update Neutrafi first.'
    case 'backup.damaged':
      return 'This backup file is damaged. Use another one.'
    default:
      return messageOf(error)
  }
}

const KEY_LENGTH = 28
/** Crockford base32 has no I, L, O and U. The app reads I and L as 1 and O as 0. */
const KEY_CHARACTER = /^[0-9A-TV-Z]$/
/** The app skips the same ones: mail and word processors make longer dashes of a dash. */
const BETWEEN_GROUPS = /[\s\u2010-\u2015-]+/

/** What is typed so far of a recovery key. Only the app can tell if it is the right one. */
export function checkTypedKey(typed: string): { ready: boolean; wrong: boolean; text: string } {
  const characters = [...typed.toUpperCase()].filter((character) => !BETWEEN_GROUPS.test(character))
  const bad = characters.find((character) => !KEY_CHARACTER.test(character))
  if (bad !== undefined)
    return { ready: false, wrong: true, text: `“${bad}” is not used in a recovery key.` }
  const missing = KEY_LENGTH - characters.length
  if (characters.length === 0)
    return { ready: false, wrong: false, text: `${KEY_LENGTH} characters, in groups of four.` }
  if (missing > 0)
    return {
      ready: false,
      wrong: false,
      text: missing === 1 ? 'One character is missing.' : `${missing} characters are missing.`,
    }
  if (missing < 0)
    return {
      ready: false,
      wrong: true,
      text: missing === -1 ? 'One character too many.' : `${-missing} characters too many.`,
    }
  return { ready: true, wrong: false, text: 'The key is complete.' }
}

/** Each character by itself, so a screen reader does not read a number or a word. */
export const spelled = (text: string) =>
  text
    .split(BETWEEN_GROUPS)
    .map((group) => [...group].join(' '))
    .join(', ')

/** "today, 14:02", or how long ago it was. */
const syncedText = (atMs: number | null) =>
  atMs === null ? 'It has not synced yet.' : `Last synced ${formatAge(atMs)}.`

export interface StatusView {
  title: string
  text: string
  tone: 'live' | 'warning' | 'danger' | 'neutral'
  icon: 'done' | 'syncing' | 'offline' | 'warning' | 'locked' | 'paused' | 'info' | 'error'
  action?:
    | {
        do: 'sync_now' | 'sign_in' | 'let_in' | 'turn_on' | 'show_failed' | 'update'
        label: string
      }
    | undefined
}

const failedText = ({ name, reason }: FailedItem) => `“${name}”: ${reason}`

/** The first card of Settings › Sync, for a computer that is signed in and has the key. */
export function statusView(state: SyncState, word: string): StatusView | null {
  if (state.phase.kind !== 'on') return null
  const { status } = state.phase
  switch (status.kind) {
    case 'up_to_date':
      if (!state.yourSound)
        return {
          title: 'Paused',
          text: 'Your sound does not sync on this computer.',
          tone: 'neutral',
          icon: 'paused',
          action: { do: 'turn_on', label: 'Turn on' },
        }
      return {
        title: 'Up to date',
        text: `Synced ${formatAge(status.syncedAtMs)} · ${holdingText(state.here)}`,
        tone: 'live',
        icon: 'done',
        action: { do: 'sync_now', label: 'Sync now' },
      }
    case 'syncing':
      return {
        // The number is not known while the account is read.
        title: status.total > 0 ? `Syncing ${status.done} of ${status.total}` : 'Syncing…',
        text: 'You can go on working.',
        tone: 'neutral',
        icon: 'syncing',
      }
    case 'offline':
      return {
        title: 'Offline',
        text:
          status.waiting === 0
            ? `It syncs by itself when you are online. ${syncedText(status.syncedAtMs)}`
            : `${count(status.waiting, 'change')} ${status.waiting === 1 ? 'waits' : 'wait'} here. ${status.waiting === 1 ? 'It syncs by itself' : 'They sync by themselves'} when you are online.`,
        tone: 'neutral',
        icon: 'offline',
      }
    case 'server_unreachable':
      return {
        title: 'Server does not answer',
        text: `Neutrafi tries again by itself. ${syncedText(status.syncedAtMs)}`,
        tone: 'warning',
        icon: 'warning',
        action: { do: 'sync_now', label: 'Try now' },
      }
    case 'signed_out':
      return {
        title: 'Sign in again',
        text: 'Your sign-in has ended. Nothing is lost, and the sound goes on.',
        tone: 'warning',
        icon: 'locked',
        action: { do: 'sign_in', label: 'Sign in…' },
      }
    case 'key_changed':
      return {
        title: `Let this ${word} in again`,
        text: 'The account was started anew on another computer, with a new key. Nothing here is lost.',
        tone: 'warning',
        icon: 'locked',
        action: { do: 'let_in', label: `Let this ${word} in…` },
      }
    case 'full':
      return {
        title: 'Storage is full',
        text: 'New profiles stay on this computer until there is room. Delete profiles or EQs you do not need, then try again.',
        tone: 'warning',
        icon: 'warning',
        action: { do: 'sync_now', label: 'Try again' },
      }
    case 'some_failed': {
      const [first] = status.failed
      const one = status.failed.length === 1
      return {
        title: one
          ? `One ${KINDS[first.kind].replace(/^(?!EQ)./, (letter) => letter.toLowerCase())} could not sync`
          : `${status.failed.length} things could not sync`,
        text: `${one ? `${failedText(first)} ` : ''}Everything else is up to date.`,
        tone: 'danger',
        icon: 'error',
        action: one
          ? { do: 'sync_now', label: 'Try again' }
          : { do: 'show_failed', label: 'Show them' },
      }
    }
    case 'needs_update':
      return {
        title: 'Update Neutrafi',
        text: `${listNames(status.savedBy)} ${status.savedBy.length === 1 ? 'runs' : 'run'} a newer version. What is new there comes in after the update.`,
        tone: 'warning',
        icon: 'info',
        action: { do: 'update', label: 'Update…' },
      }
    case 'waiting_for_measurement':
      return {
        title: 'Waits for the measurement',
        text: 'A measurement or a test plays. Sync goes on when it ends.',
        tone: 'neutral',
        icon: 'paused',
      }
  }
}

/** One line on Home. Only the first of them shows; the others wait behind it. */
export type SyncNews =
  | { kind: 'join'; id: string; request: Extract<JoinRequest, { step: 'asked' }> }
  | { kind: 'question'; id: string; question: SyncQuestion }
  | { kind: 'status'; id: 'signed_out' | 'key_changed' | 'full' }
  | { kind: 'notice'; id: string; notice: SyncNoticeOnly }

const NOTICE_ORDER: SyncNoticeOnly['kind'][] = [
  'changed_while_playing',
  'kept_both',
  'output_offer',
]

/**
 * What to show above the page, the most urgent first: somebody waits for an
 * answer, then a decision, then what stopped sync, then what happened.
 * Only the computer that asks shows on every page. `closed` is the status the
 * person has closed.
 */
export function syncNews(state: SyncState, home: boolean, closed: string | null): SyncNews[] {
  const joins = state.joinRequests.flatMap((request): SyncNews[] =>
    request.step === 'asked' ? [{ kind: 'join', id: request.id, request }] : [],
  )
  if (!home) return joins
  const status = state.phase.kind === 'on' ? state.phase.status.kind : null
  const stopped = status === 'signed_out' || status === 'key_changed' || status === 'full'
  return [
    ...joins,
    ...state.questions.map((question): SyncNews => ({
      kind: 'question',
      id: question.id,
      question,
    })),
    ...(stopped && status !== closed ? [{ kind: 'status' as const, id: status }] : []),
    ...state.notices
      .toSorted((left, right) => NOTICE_ORDER.indexOf(left.kind) - NOTICE_ORDER.indexOf(right.kind))
      .map((notice): SyncNews => ({ kind: 'notice', id: notice.id, notice })),
  ]
}
