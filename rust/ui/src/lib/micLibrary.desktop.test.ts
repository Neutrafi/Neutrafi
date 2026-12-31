import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { MicLibrary, SavedMic } from './micLibrary'

const app = vi.hoisted(() => ({
  call: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
  changed: () => undefined as void,
}))
vi.mock('./shell', () => ({ isTauri: true }))
vi.mock('./api', () => ({
  call: app.call,
  subscribe: (_event: string, onEvent: () => void) => {
    app.changed = onEvent
    return Promise.resolve(() => undefined)
  },
}))

const MICS = 'neutrafi.mics.v1'
const BY_INPUT = 'neutrafi.micByDevice.v1'

const mic = (id: string): SavedMic => ({
  id,
  model: `Mic ${id}`,
  serial: null,
  orientation: null,
  sensitivityDb: null,
  range: '20–20000 Hz',
  points: 2,
  fileName: `${id}.txt`,
  calibrationText: `text ${id}`,
  addedAt: '2026-01-01T00:00:00.000Z',
})

/** The files of the app, with the rules of mic_library.rs that matter here. */
let disk: { mics: SavedMic[]; defaultId: string | null; byInput: Record<string, string> }
let refused: string[]

async function answer(command: string, args: Record<string, unknown> = {}): Promise<unknown> {
  await Promise.resolve()
  switch (command) {
    case 'mics_list':
      return structuredClone({ ...disk, unreadable: ['bad.txt'] })
    case 'mics_import': {
      const old = args.old as typeof disk
      disk = { ...old, mics: old.mics.filter((item) => !refused.includes(item.id)) }
      return refused
    }
    case 'mics_save':
      disk.mics.push(args.mic as SavedMic)
      break
    case 'mics_delete':
      disk.mics = disk.mics.filter((item) => item.id !== args.id)
      break
    case 'mics_set_default':
      disk.defaultId = args.id as string | null
      break
    case 'mics_remember_input':
      disk.byInput[args.input as string] = args.id as string
  }
  app.changed()
  return undefined
}

const commands = () => app.call.mock.calls.map(([command]) => command)

let lib: typeof import('./micLibrary')
beforeEach(async () => {
  localStorage.clear()
  disk = { mics: [], defaultId: null, byInput: {} }
  refused = []
  app.call.mockReset().mockImplementation(answer)
  vi.resetModules()
  lib = await import('./micLibrary')
})

const seen = () => {
  const { mics, defaultId }: MicLibrary = lib.loadMicLibrary()
  return { ids: mics.map((item) => item.id), defaultId }
}

describe('the microphone files of the desktop app', () => {
  it('moves the old list once, and forgets it when every file is written', async () => {
    localStorage.setItem(MICS, JSON.stringify({ mics: [mic('a'), mic('b')], defaultId: 'b' }))
    localStorage.setItem(BY_INPUT, JSON.stringify({ umik: 'a' }))
    lib.startMicLibrary()
    expect(seen()).toEqual({ ids: ['a', 'b'], defaultId: 'b' })
    expect(localStorage.getItem(MICS)).not.toBeNull()

    await vi.waitFor(() => expect(lib.loadMicLibrary().unreadable).toEqual(['bad.txt']))
    expect(seen()).toEqual({ ids: ['a', 'b'], defaultId: 'b' })
    expect(lib.loadMicByDevice()).toEqual({ umik: 'a' })
    expect(localStorage.length).toBe(0)
    expect(commands()).toEqual(['mics_import', 'mics_list'])
  })

  it('keeps a file that could not be written, and shows it', async () => {
    refused = ['b']
    localStorage.setItem(MICS, JSON.stringify({ mics: [mic('a'), mic('b')], defaultId: 'a' }))
    lib.startMicLibrary()
    await vi.waitFor(() => expect(lib.loadMicLibrary().unreadable).toBeDefined())
    expect(seen().ids).toEqual(['a', 'b'])
    expect(JSON.parse(localStorage.getItem(MICS) ?? '{}')).toMatchObject({ mics: [{ id: 'b' }] })

    lib.removeMic('b')
    expect(seen().ids).toEqual(['a'])
    expect(JSON.parse(localStorage.getItem(MICS) ?? '{}')).toMatchObject({ mics: [] })
    await vi.waitFor(() => expect(commands()).toContain('mics_delete'))
  })

  it('deletes the written file too after a move that failed halfway', async () => {
    app.call.mockImplementation(async (command, args) => {
      if (command !== 'mics_import') return answer(command, args)
      // The files are written, the choices are not.
      disk.mics = structuredClone((args?.old as typeof disk).mics)
      throw new Error('disk full')
    })
    localStorage.setItem(MICS, JSON.stringify({ mics: [mic('a'), mic('b')], defaultId: 'a' }))
    lib.startMicLibrary()
    await vi.waitFor(() => expect(lib.loadMicLibrary().unreadable).toBeDefined())

    lib.removeMic('b')
    await vi.waitFor(() => expect(disk.mics.map((item) => item.id)).toEqual(['a']))
    app.changed()
    await vi.waitFor(() => expect(commands().at(-1)).toBe('mics_list'))
    expect(seen().ids).toEqual(['a'])
  })

  it('keeps the whole old list when the app does not answer', async () => {
    app.call.mockRejectedValue(new Error('no data folder'))
    const old = JSON.stringify({ mics: [mic('a')], defaultId: 'a' })
    localStorage.setItem(MICS, old)
    lib.startMicLibrary()
    await vi.waitFor(() => expect(commands()).toEqual(['mics_import', 'mics_list']))
    expect(localStorage.getItem(MICS)).toBe(old)
    expect(seen()).toEqual({ ids: ['a'], defaultId: 'a' })
  })

  it('shows a change at once and sends the changes in their order', async () => {
    disk.mics = [mic('a')]
    disk.defaultId = 'a'
    lib.startMicLibrary()
    await vi.waitFor(() => expect(seen().ids).toEqual(['a']))
    const events = vi.fn()
    window.addEventListener('neutrafi:mics-changed', events)

    // As the phone calibration does it: the new file must not stay the default.
    const added = lib.addMic(mic('phone')).mics[1].id
    lib.setDefaultMic('a')
    lib.rememberMicForDevice('umik', added)
    expect(added).not.toBe('phone')
    expect(seen()).toEqual({ ids: ['a', added], defaultId: 'a' })
    expect(lib.loadMicByDevice()).toEqual({ umik: added })
    expect(events).toHaveBeenCalled()

    await vi.waitFor(() => expect(disk.byInput).toEqual({ umik: added }))
    expect(disk.defaultId).toBe('a')
    expect(commands().filter((command) => command !== 'mics_list')).toEqual([
      'mics_save',
      'mics_set_default',
      'mics_set_default',
      'mics_remember_input',
    ])
  })

  it('takes back a change that failed, and shows one from another computer', async () => {
    disk.mics = [mic('a')]
    lib.startMicLibrary()
    await vi.waitFor(() => expect(seen().ids).toEqual(['a']))
    app.call.mockImplementationOnce(() => {
      queueMicrotask(app.changed)
      return Promise.reject(new Error('disk full'))
    })
    lib.removeMic('a')
    expect(seen().ids).toEqual([])
    await vi.waitFor(() => expect(seen().ids).toEqual(['a']))

    disk.mics.push(mic('synced'))
    app.changed()
    await vi.waitFor(() => expect(seen().ids).toEqual(['a', 'synced']))
  })
})
