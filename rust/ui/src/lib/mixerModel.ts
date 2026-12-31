import type { Cell, Change, Control, MixerState } from './mixerApi'

/** Levels at or below this are off. */
export const OFF_DB = -128

export const FADER_STEPS = 1000

/** Where a fader stands for a level: fine near the top, wide near off. */
export function faderPosition(db: number, max: number): number {
  const travel = Math.max(0, Math.min(1, (max - db) / (max - OFF_DB)))
  return Math.round((1 - Math.sqrt(travel)) * FADER_STEPS)
}

/** The level a fader position stands for, in half dB. */
export function faderDb(position: number, max: number): number {
  const left = 1 - position / FADER_STEPS
  const db = max - (max - OFF_DB) * left * left
  // `|| 0` turns -0 into 0.
  return Math.max(OFF_DB, Math.min(max, Math.round(db * 2) / 2)) || 0
}

/** "Off", or the number with at most one decimal and no unit. */
export function formatLevel(db: number): string {
  return db <= OFF_DB ? 'Off' : String(Math.round(db * 10) / 10)
}

export function levelText(db: number | null): string {
  if (db === null) return 'Unknown'
  return db <= OFF_DB ? 'Off' : `${formatLevel(db)} dB`
}

/** A typed level inside its limits, or null for nonsense. */
export function parseLevel(text: string, max: number): number | null {
  const typed = text.trim().replace('−', '-').replace(',', '.')
  if (typed.toLowerCase() === 'off') return OFF_DB
  const value = Number(typed)
  if (typed === '' || !Number.isFinite(value)) return null
  return Math.max(OFF_DB, Math.min(max, value))
}

export function panText(pan: number): string {
  const percent = Math.round((pan - 0.5) * 200)
  if (percent === 0) return 'Centre'
  return `${percent < 0 ? 'Left' : 'Right'} ${Math.abs(percent)} %`
}

/** What a change sets, so that a newer one replaces an older one. */
export function changeKey(change: Change): string {
  switch (change.type) {
    case 'mixLevel':
      return `mixLevel:${change.mix}`
    case 'switch':
    case 'controlLevel':
    case 'choice':
      return `control:${change.control}`
    default:
      return `${change.type}:${change.source}:${change.mix}`
  }
}

function changedCell(cell: Cell, change: Change): Cell {
  switch (change.type) {
    case 'level':
      return {
        levelDb: change.db,
        pan: cell.pan ?? 0.5,
        muted: cell.muted ?? false,
        soloed: cell.soloed ?? false,
      }
    case 'pan':
      return { ...cell, pan: change.pan }
    case 'mute':
      return { ...cell, muted: change.on }
    case 'solo':
      return { ...cell, soloed: change.on }
    default:
      return cell
  }
}

function changedControl(control: Control, change: Change): Control {
  if (!('control' in change) || change.control !== control.id) return control
  if (change.type === 'switch' && control.kind === 'switch') return { ...control, on: change.on }
  if (change.type === 'controlLevel' && control.kind === 'level') {
    return { ...control, db: change.db }
  }
  if (change.type === 'choice' && control.kind === 'choice') {
    return { ...control, option: change.option }
  }
  return control
}

/** The mixer as it looks once `change` has reached the unit. */
export function applyChange(state: MixerState, change: Change): MixerState {
  if (change.type === 'mixLevel') {
    return {
      ...state,
      mixes: state.mixes.map((mix, index) =>
        index === change.mix ? { ...mix, levelDb: change.db } : mix,
      ),
    }
  }
  if ('control' in change) {
    return {
      ...state,
      controls: state.controls.map((control) => changedControl(control, change)),
    }
  }
  return {
    ...state,
    sources: state.sources.map((source, index) =>
      index === change.source
        ? {
            ...source,
            cells: source.cells.map((cell, mix) =>
              mix === change.mix ? changedCell(cell, change) : cell,
            ),
          }
        : source,
    ),
  }
}
