/**
 * Data and pure helpers for the Emulation tab.
 *
 * The audio itself runs in the desktop Emulation stage (emulation_commands.rs).
 * These helpers keep the round of marked devices, with its cap of four, and the
 * one place that turns the page controls into `EmulationSettings`.
 */
import type { EmulationSettings } from '../types'

export interface EmulationDevice {
  id: string
  name: string
  summary: string
}

export const MAX_TRANSLATION_DEVICES = 4

/** The id of the row that plays the user's own filter file. */
export const USER_FILE_DEVICE_ID = 'my-file'

export const BUILT_IN_ORIGIN = 'Built-in model · Our own approximation, not a measured device.'

/** Built-in ids match `BUILT_IN_DEVICES` in emulation_commands.rs. */
export const TRANSLATION_DEVICES: ReadonlyArray<EmulationDevice> = [
  { id: 'laptop', name: 'Laptop', summary: 'Small sealed speakers, thin bass' },
  { id: 'phone', name: 'Phone', summary: 'Mono-ish, 500 Hz–8 kHz' },
  { id: 'earbuds', name: 'Earbuds', summary: 'Sealed fit, lifted 2–5 kHz' },
  { id: 'car', name: 'Car', summary: 'Cabin gain, 60–120 Hz' },
  { id: 'club', name: 'Club PA', summary: 'Sub-heavy, long low end' },
  { id: 'tv', name: 'TV bar', summary: 'Thin, narrow stereo image' },
  { id: 'cube', name: 'Mix cube', summary: 'Mid-forward, no sub' },
  { id: USER_FILE_DEVICE_ID, name: 'Your file', summary: 'Equalizer APO filter text' },
]

/** The devices Prev and Next go through before the user changes the marks. */
export const DEFAULT_MARKS: ReadonlyArray<string> = ['laptop', 'phone', 'car', 'tv']

export interface TranslationSelectionResult {
  selection: string[]
  accepted: boolean
  message: string | null
}

/**
 * Mark or unmark one device while enforcing the cap of four. Marking a fifth
 * returns the unchanged marks and a sentence the UI can show inline.
 */
export function toggleTranslationDevice(
  selection: readonly string[],
  id: string,
  max = MAX_TRANSLATION_DEVICES,
): TranslationSelectionResult {
  if (!TRANSLATION_DEVICES.some((candidate) => candidate.id === id)) {
    return { selection: [...selection], accepted: false, message: 'That device is not available.' }
  }
  if (selection.includes(id)) {
    return {
      selection: selection.filter((candidate) => candidate !== id),
      accepted: true,
      message: null,
    }
  }
  if (selection.length >= max) {
    return {
      selection: [...selection],
      accepted: false,
      message: `Up to ${max} devices at once. Deselect one first.`,
    }
  }
  return { selection: [...selection, id], accepted: true, message: null }
}

/**
 * The device Prev or Next plays: the marked ones in the order of the list. From
 * a device outside the round, Next starts with the first and Prev with the last.
 */
export function stepDevice(
  marks: readonly string[],
  playing: string | null,
  direction: 1 | -1,
): string | null {
  const round = TRANSLATION_DEVICES.map((device) => device.id).filter((id) => marks.includes(id))
  if (round.length === 0) return null
  const at = playing === null ? -1 : round.indexOf(playing)
  if (at < 0) return round[direction === 1 ? 0 : round.length - 1]
  return round[(at + direction + round.length) % round.length]
}

/** The plain path: no override. */
export const IDLE_EMULATION: EmulationSettings = { mix: 'stereo', offsetDb: 0, device: null }

/** The Emulation stage's level offset range, in dB (emulation_commands.rs). */
export const MIN_EMULATION_OFFSET_DB = -40
export const MAX_EMULATION_OFFSET_DB = 6

export type Solo = 'both' | 'left' | 'right'

/** Everything on the page that changes what is heard. */
export interface EmulationControls {
  /** The device that plays, or null for your sound. */
  device: string | null
  /** The user's filter file, kept only while the page is open. */
  file: { name: string; text: string } | null
  /** Emulation level on top of the level match, in dB. Only with a device. */
  levelDb: number
  mono: boolean
  solo: Solo
  /** Play at the reference level, `referenceDb` below your level. */
  reference: boolean
  referenceDb: number
}

export const IDLE_CONTROLS: EmulationControls = {
  device: null,
  file: null,
  levelDb: 0,
  mono: false,
  solo: 'both',
  reference: false,
  referenceDb: -10,
}

/** What the stage is asked to play for the controls. Solo wins over mono. */
export function emulationSettings(controls: EmulationControls): EmulationSettings {
  const { device: id, file, mono, solo } = controls
  const device: EmulationSettings['device'] =
    id === null
      ? null
      : id === USER_FILE_DEVICE_ID
        ? file && { kind: 'file', name: file.name, text: file.text }
        : { kind: 'builtIn', id }
  const offsetDb = (device ? controls.levelDb : 0) + (controls.reference ? controls.referenceDb : 0)
  return {
    mix: solo !== 'both' ? solo : mono ? 'mono' : 'stereo',
    offsetDb: Math.min(MAX_EMULATION_OFFSET_DB, Math.max(MIN_EMULATION_OFFSET_DB, offsetDb)),
    device,
  }
}

export function formatDb(db: number): string {
  return `${db > 0 ? '+' : db < 0 ? '−' : ''}${Math.abs(db).toFixed(1)} dB`
}

/** The name of what plays: the device, the user's file, or your sound. */
export function playingName(controls: EmulationControls): string {
  if (controls.device === null) return 'Your sound'
  if (controls.device === USER_FILE_DEVICE_ID && controls.file) return controls.file.name
  return TRANSLATION_DEVICES.find((device) => device.id === controls.device)?.name ?? 'Your sound'
}

/** Header pill text for an active override, or null when nothing is changed. */
export function emulationSummary(settings: EmulationSettings): string | null {
  const parts: string[] = []
  const device = settings.device
  if (device?.kind === 'builtIn') {
    parts.push(
      TRANSLATION_DEVICES.find((candidate) => candidate.id === device.id)?.name ?? device.id,
    )
  } else if (device?.kind === 'file') {
    parts.push(device.name || 'Your file')
  }
  if (settings.mix === 'mono') parts.push('Mono')
  if (settings.mix === 'left') parts.push('Solo L')
  if (settings.mix === 'right') parts.push('Solo R')
  if (settings.offsetDb !== 0) parts.push(formatDb(settings.offsetDb))
  return parts.length > 0 ? `Emulation · ${parts.join(' · ')}` : null
}

export function buildEmulationReport(controls: EmulationControls, note: string): string {
  const solo = controls.solo === 'both' ? 'Both' : controls.solo === 'left' ? 'Left' : 'Right'
  return [
    'Neutrafi emulation report',
    '',
    `Device: ${playingName(controls)}`,
    `Emulation level: ${controls.device === null ? 'off' : formatDb(controls.levelDb)}`,
    `Mono: ${controls.mono ? 'on' : 'off'}`,
    `Solo: ${solo}`,
    `Reference level: ${controls.reference ? `${formatDb(controls.referenceDb)} (relative)` : 'off'}`,
    `Note: ${note.trim() || '(none)'}`,
    'No audio, track metadata or identifiers are included.',
  ].join('\n')
}
