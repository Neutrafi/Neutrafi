import { describe, expect, it } from 'vitest'
import { ApiError } from './api'
import { mockInvoke, resetSyncMock, setMockSync } from './mock'
import {
  addressProblem,
  backupProblem,
  checkTypedKey,
  computerWord,
  holdingText,
  recoveryKeyProblem,
  spelled,
  statusView,
  syncNews,
  systemName,
} from './sync'
import type { SyncState } from './syncApi'

const KEY = 'K7QM-2XPD-9R4T-HW3E-6BNA-V8YC-5JZG'

async function stateOf(name: Parameters<typeof setMockSync>[0]): Promise<SyncState> {
  resetSyncMock()
  setMockSync(name)
  return mockInvoke<SyncState>('sync_state')
}

describe('checkTypedKey', () => {
  it.each([
    ['', '28 characters, in groups of four.'],
    [KEY.slice(0, -1), 'One character is missing.'],
    ['K7QM 2XPD', '20 characters are missing.'],
    [`${KEY}2`, 'One character too many.'],
    [`${KEY}22`, '2 characters too many.'],
    ['K7QU', '“U” is not used in a recovery key.'],
    ['K7Q?', '“?” is not used in a recovery key.'],
  ])('%s is not ready: %s', (typed, text) => {
    expect(checkTypedKey(typed)).toMatchObject({ ready: false, text })
  })

  it.each([
    KEY,
    KEY.toLowerCase(),
    KEY.replaceAll('-', '  '),
    KEY.replaceAll('-', '\u2010'),
    KEY.replaceAll('-', '\u2013'),
    KEY.replaceAll('-', ' \u2015 '),
    // The app reads these as 1, 1 and 0.
    'IL0O'.repeat(7),
  ])('%s has the right form', (typed) => {
    expect(checkTypedKey(typed)).toMatchObject({ ready: true, wrong: false })
  })
})

describe('words', () => {
  it('counts one and many', () => {
    expect(holdingText({ profiles: 1, eqs: 0, microphones: 2 })).toBe(
      '1 profile, 0 EQs, 2 microphone files',
    )
  })

  it('spells a number and a key', () => {
    expect(spelled('482 913')).toBe('4 8 2, 9 1 3')
    expect(spelled('K7QM-2XPD')).toBe('K 7 Q M, 2 X P D')
    expect(spelled('K7QM\u20132XPD')).toBe('K 7 Q M, 2 X P D')
  })

  it('names the computer as its system does', () => {
    expect([computerWord('macos'), computerWord('windows'), computerWord('linux')]).toEqual([
      'Mac',
      'PC',
      'computer',
    ])
    expect(computerWord(undefined)).toBe('computer')
  })

  it('takes no word of another computer for the name of a system', () => {
    expect(systemName('mac')).toBe('macOS')
    expect(systemName('Click here')).toBeNull()
  })
})

describe('problems', () => {
  const error = (code: string) => new ApiError({ code, message: 'From the app.' })

  it('says for each address what is wrong, with the name of the server', () => {
    const said = ['sync.address', 'sync.no_answer', 'sync.certificate', 'sync.not_a_sync_server']
    const texts = said.map((code) => addressProblem(error(code), 'sync.mira.home'))
    expect(new Set(texts).size).toBe(4)
    expect(texts).not.toContain('From the app.')
    expect(texts[1]).toContain('No answer from sync.mira.home.')
  })

  it('shows the sentence of the app for everything else', () => {
    for (const explain of [recoveryKeyProblem, backupProblem])
      expect(explain(error('something.new'))).toBe('From the app.')
    expect(addressProblem(error('sync.other_version'), 'x')).toBe('From the app.')
  })
})

describe('statusView', () => {
  it.each([
    ['on', 'Up to date', 'sync_now'],
    ['paused', 'Paused', 'turn_on'],
    ['syncing', 'Syncing 3 of 12', undefined],
    ['offline', 'Offline', undefined],
    ['unreachable', 'Server does not answer', 'sync_now'],
    ['signed-out', 'Sign in again', 'sign_in'],
    ['key-changed', 'Let this Mac in again', 'let_in'],
    ['full', 'Storage is full', 'sync_now'],
    ['failed', 'One EQ could not sync', 'sync_now'],
    ['failed-many', '3 things could not sync', 'show_failed'],
    ['update', 'Update Neutrafi', 'update'],
    ['measuring', 'Waits for the measurement', undefined],
  ] as const)('%s: %s', async (name, title, action) => {
    const view = statusView(await stateOf(name), 'Mac')
    expect(view?.title).toBe(title)
    expect(view?.action?.do).toBe(action)
  })

  it('shows no number while the account is read', async () => {
    const state = await stateOf('syncing')
    state.phase = { kind: 'on', status: { kind: 'syncing', done: 0, total: 0 } }
    expect(statusView(state, 'Mac')?.title).toBe('Syncing…')
  })

  it('says how many changes wait while offline', async () => {
    const state = await stateOf('offline')
    expect(statusView(state, 'Mac')?.text).toBe(
      '3 changes wait here. They sync by themselves when you are online.',
    )
    state.phase = { kind: 'on', status: { kind: 'offline', waiting: 1, syncedAtMs: null } }
    expect(statusView(state, 'Mac')?.text).toBe(
      '1 change waits here. It syncs by itself when you are online.',
    )
  })
})

describe('syncNews', () => {
  it('puts the person who waits first, then what stopped, then what happened', async () => {
    const state = await stateOf('many')
    state.questions = (await stateOf('deleted-in-use')).questions
    expect(syncNews(state, true, null).map(({ id }) => id)).toEqual([
      'join-1',
      'question-1',
      'full',
      'changed-playing',
      'kept-both',
      'output-offer',
    ])
  })

  it('shows only the computer that asks beside Home', async () => {
    expect(syncNews(await stateOf('many'), false, null).map(({ id }) => id)).toEqual(['join-1'])
  })

  it('leaves out the status that was closed, but not the next one', async () => {
    const full = await stateOf('full')
    expect(syncNews(full, true, 'full')).toEqual([])
    expect(syncNews(full, true, 'signed_out')).toHaveLength(1)
  })
})
