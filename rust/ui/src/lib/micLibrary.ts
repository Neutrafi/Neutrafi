import { call, subscribe } from './api'
import { isTauri } from './shell'

/**
 * The microphone calibration library, the same for every screen (Microphones,
 * the survey, the hub). It keeps the raw file text, so a file can be used again
 * without picking it again.
 *
 * The desktop app keeps the files on disk and this module holds a copy, so the
 * screens read it at once and see each change at once. The browser preview keeps
 * them in `localStorage`, where older versions of the app had them too.
 */

export interface SavedMic {
  id: string
  model: string
  serial: string | null
  orientation: 0 | 30 | 90 | null
  sensitivityDb: number | null
  range: string
  points: number
  fileName: string
  /** The raw file text, needed to re-import it later. */
  calibrationText: string
  /** The paired phone a calibration made in the app belongs to. */
  phoneId?: string
  /** Lowercase hex SHA-256 of the file; older entries have none. */
  sha256?: string
  /** ISO date */
  addedAt: string
}

export interface MicLibrary {
  mics: SavedMic[]
  defaultId: string | null
  /** Names of the files on disk that could not be read. */
  unreadable?: string[]
}

export const MIC_LIBRARY_KEY = 'neutrafi.mics.v1'
export const MIC_BY_DEVICE_KEY = 'neutrafi.micByDevice.v1'

/** The copy of what the app has on disk; null before its first answer. */
let held: (MicLibrary & { byInput: Record<string, string> }) | null = null

/** First line of every file `room_phone_transfer` writes. */
export const PHONE_FILE_HEADER = '* Neutrafi phone mic calibration'

export function isPhoneCalibration(text: string): boolean {
  return text.startsWith(PHONE_FILE_HEADER)
}

function isSavedMic(value: unknown): value is SavedMic {
  if (typeof value !== 'object' || value === null) return false
  const mic = value as Partial<SavedMic>
  return (
    typeof mic.id === 'string' &&
    typeof mic.model === 'string' &&
    typeof mic.fileName === 'string' &&
    typeof mic.calibrationText === 'string'
  )
}

export function loadMicLibrary(): MicLibrary {
  return held ?? browserLibrary()
}

/** Never throws: a disabled or corrupt store reads as an empty library. */
function browserLibrary(): MicLibrary {
  try {
    const raw = window.localStorage.getItem(MIC_LIBRARY_KEY)
    const parsed = raw ? (JSON.parse(raw) as Partial<MicLibrary>) : null
    const mics = Array.isArray(parsed?.mics) ? parsed.mics.filter(isSavedMic) : []
    const savedDefault = parsed?.defaultId
    const defaultId =
      savedDefault === null
        ? null
        : typeof savedDefault === 'string' && mics.some((mic) => mic.id === savedDefault)
          ? savedDefault
          : (mics[0]?.id ?? null)
    return { mics, defaultId }
  } catch {
    return { mics: [], defaultId: null }
  }
}

/** Shows the library to every screen. Never throws: a full store breaks no screen. */
export function saveMicLibrary(library: MicLibrary): void {
  if (isTauri) held = { byInput: loadMicByDevice(), ...held, ...library }
  else saveInBrowser(library)
  window.dispatchEvent(new Event('neutrafi:mics-changed'))
}

function saveInBrowser(library: MicLibrary): void {
  try {
    window.localStorage.setItem(MIC_LIBRARY_KEY, JSON.stringify(library))
  } catch {
    /* a disabled store never breaks the screen */
  }
}

let queue: Promise<void> = Promise.resolve()
let queued = 0

/**
 * The app runs commands side by side, so each one here waits for the one before.
 * The app itself tells the person of a failed change, and the list that follows
 * takes it back.
 */
function inOrder(work: () => Promise<unknown>): void {
  if (!isTauri) return
  queued += 1
  const done = () => {
    queued -= 1
  }
  queue = queue.then(work).then(done, done)
}

function refresh(): void {
  inOrder(async () => {
    const list = await call<NonNullable<typeof held>>('mics_list')
    // A change that waits is on the screen already, and a new list follows it.
    if (queued > 1) return
    const isHere = (id: string) => list.mics.some((mic) => mic.id === id)
    const left = browserLibrary().mics.filter((mic) => !isHere(mic.id))
    saveMicLibrary({ ...list, mics: [...list.mics, ...left] })
  })
}

/** Moves what an older version kept in the browser; what cannot be written stays there. */
async function moveToDisk(): Promise<void> {
  const old = browserLibrary()
  if (old.mics.length === 0) return
  const byInput = browserMicByDevice()
  const left = await call<string[]>('mics_import', { old: { ...old, byInput } })
  const mics = old.mics.filter((mic) => left.includes(mic.id))
  if (mics.length > 0) return saveInBrowser({ ...old, mics })
  window.localStorage.removeItem(MIC_LIBRARY_KEY)
  window.localStorage.removeItem(MIC_BY_DEVICE_KEY)
}

/** The main window calls this once. Returns how to stop. */
export function startMicLibrary(): () => void {
  inOrder(moveToDisk)
  refresh()
  const listening = subscribe('mics://changed', refresh)
  return () => void listening.then((stop) => stop())
}

/** Appends the mic, makes it default, saves and returns the new library. */
export function addMic(mic: Omit<SavedMic, 'id' | 'addedAt'>): MicLibrary {
  const library = loadMicLibrary()
  const existing = library.mics.find((item) => item.calibrationText === mic.calibrationText)
  if (existing) return setDefaultMic(existing.id)
  const saved: SavedMic = {
    ...mic,
    id: `mic-${crypto.randomUUID()}`,
    addedAt: new Date().toISOString(),
  }
  saveMicLibrary({ ...library, mics: [...library.mics, saved] })
  inOrder(() => call('mics_save', { mic: saved }))
  return setDefaultMic(saved.id)
}

/** Removes the mic; a removed default falls to the first remaining mic. */
export function removeMic(id: string): MicLibrary {
  const library = loadMicLibrary()
  const old = browserLibrary()
  const mics = library.mics.filter((mic) => mic.id !== id)
  const defaultId =
    library.defaultId === id || !mics.some((mic) => mic.id === library.defaultId)
      ? (mics[0]?.id ?? null)
      : library.defaultId
  const next: MicLibrary = { ...library, mics, defaultId }
  saveMicLibrary(next)
  if (isTauri && old.mics.some((mic) => mic.id === id)) {
    saveInBrowser({ ...old, mics: old.mics.filter((mic) => mic.id !== id) })
  }
  // Also then: a move that failed halfway leaves the file in both places.
  inOrder(() => call('mics_delete', { id }))
  return next
}

export function setDefaultMic(id: string | null): MicLibrary {
  const library = loadMicLibrary()
  const next: MicLibrary = {
    ...library,
    defaultId:
      id === null
        ? null
        : library.mics.some((mic) => mic.id === id)
          ? id
          : (library.mics[0]?.id ?? null),
  }
  saveMicLibrary(next)
  inOrder(() => call('mics_set_default', { id: next.defaultId }))
  return next
}

/** Which file belongs to which input of this computer. */
export function loadMicByDevice(): Record<string, string> {
  return { ...(held?.byInput ?? browserMicByDevice()) }
}

/** Never throws: a disabled or corrupt store reads as no memory. */
function browserMicByDevice(): Record<string, string> {
  try {
    const raw = window.localStorage.getItem(MIC_BY_DEVICE_KEY)
    const parsed: unknown = raw ? JSON.parse(raw) : null
    if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return {}
    return Object.fromEntries(
      Object.entries(parsed).filter(
        (entry): entry is [string, string] => typeof entry[1] === 'string',
      ),
    )
  } catch {
    return {}
  }
}

/** Remember the user's "Which mic?" answer for an input; `null` forgets it. */
export function rememberMicForDevice(deviceUid: string, micId: string | null): void {
  const byInput = loadMicByDevice()
  if (micId) byInput[deviceUid] = micId
  else delete byInput[deviceUid]
  if (isTauri) {
    held = { ...loadMicLibrary(), byInput }
    inOrder(() => call('mics_remember_input', { input: deviceUid, id: micId }))
    return
  }
  try {
    window.localStorage.setItem(MIC_BY_DEVICE_KEY, JSON.stringify(byInput))
  } catch {
    /* a disabled store never breaks the setup step */
  }
}

export function defaultMic(library?: MicLibrary): SavedMic | null {
  const current = library ?? loadMicLibrary()
  return current.mics.find((mic) => mic.id === current.defaultId) ?? null
}

/**
 * The library entry of the file a survey uses. Files of two mics can share a
 * name, so the text decides; older drafts kept only the name.
 */
export function savedMicFor(
  library: MicLibrary,
  file: { fileName: string; calibrationText?: string },
): SavedMic | null {
  const match =
    file.calibrationText === undefined
      ? library.mics.findLast((mic) => mic.fileName === file.fileName)
      : library.mics.find((mic) => mic.calibrationText === file.calibrationText)
  return match ?? null
}
