import { call } from './api'

/** How far a control of the mixer is verified, from the support matrix. */
export type Support = 'tested' | 'reported' | 'notTested'

export const SUPPORT_WORDS: Record<Support, string> = {
  tested: 'Tested',
  reported: 'Reported',
  notTested: 'Not tested',
}

export interface MixerUnit {
  id: string
  name: string
}

/** One source in one mix. Null is unknown: not reported and not set yet. */
export interface Cell {
  levelDb: number | null
  /** 0 is left, 1 is right. */
  pan: number | null
  muted: boolean | null
  soloed: boolean | null
  /** The unit has no such path from this source to this mix. */
  absent: boolean
}

export interface MixSource {
  name: string
  /** A stereo pair: its pan is a balance. */
  stereo: boolean
  /** Whether the unit has these for a source at all. */
  pan: boolean
  mute: boolean
  solo: boolean
  cells: Cell[]
}

export type Control = {
  id: string
  name: string
  /** The source whose strip it sits on; null is the monitor section. */
  source: number | null
  support: Support
  /** Turning it on can harm something, so it takes a second press. */
  confirm: boolean
  /** Controls with a section of their own, outside the strips and the monitor. */
  group: string | null
} & (
  | { kind: 'switch'; on: boolean | null }
  | { kind: 'level'; db: number | null; min: number; max: number }
  | { kind: 'choice'; option: number | null; options: string[] }
)

export interface MixerState {
  id: string
  name: string
  /** A mix without a level of its own has `hasLevel` false. */
  mixes: Array<{ name: string; levelDb: number | null; hasLevel: boolean }>
  sources: MixSource[]
  controls: Control[]
  /** The sound outputs of the unit; their volume is the monitor level. */
  outputs: Array<{ id: string; support: Support }>
  stripSupport: Support
  mixLevelSupport: Support
  /** Why the unit cannot be reached now. */
  notice: string | null
  /** The loudest a source and a mix go. */
  sourceMaxDb: number
  mixMaxDb: number
  /** The unit keeps its mix itself and reports it, so none is saved here. */
  keepsMix: boolean
  /** What is turned on the unit can show up: see `waitMixer`. */
  live: boolean
  canRestore: boolean
}

export type Change =
  | { type: 'level'; source: number; mix: number; db: number }
  | { type: 'pan'; source: number; mix: number; pan: number }
  | { type: 'mute'; source: number; mix: number; on: boolean }
  | { type: 'solo'; source: number; mix: number; on: boolean }
  | { type: 'mixLevel'; mix: number; db: number }
  | { type: 'switch'; control: string; on: boolean }
  | { type: 'controlLevel'; control: string; db: number }
  | { type: 'choice'; control: string; option: number }

/** Sends nothing to a device. */
export const listMixers = (): Promise<MixerUnit[]> => call<MixerUnit[]>('mixer_list')

/** Reads what the unit reports. */
export const getMixer = (id: string): Promise<MixerState> => call<MixerState>('mixer_state', { id })

/** Writes the one thing the user moved. */
export const applyMixer = (id: string, change: Change): Promise<MixerState> =>
  call<MixerState>('mixer_apply', { id, change })

/** Sends the saved last mix. Only a button press calls this. */
export const restoreMixer = (id: string): Promise<MixerState> =>
  call<MixerState>('mixer_restore', { id })

/** For a `live` mixer: resolves once it may look different. True: read it again. */
export const waitMixer = (id: string): Promise<boolean> => call<boolean>('mixer_wait', { id })
