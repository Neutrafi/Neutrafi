import type { Cell, Change, Control, MixerState } from './mixerApi'

/** Levels at or below this are off. */
export const OFF_DB = -128

export const FADER_STEPS = 1000

/**
 * How a fader spreads its travel. One that only lowers is fine near the top and
 * wide near the bottom; one that adds gain, like a preamp, is even.
 */
const taper = (max: number) => (max > 0 ? 1 : 2)

/** Where a fader from `min` to `max` stands for a level. */
export function faderPosition(db: number, max: number, min = OFF_DB): number {
  const travel = Math.max(0, Math.min(1, (max - db) / (max - min)))
  return Math.round((1 - travel ** (1 / (min > OFF_DB ? taper(max) : 2))) * FADER_STEPS)
}

/** The level a fader position stands for, in half dB. */
export function faderDb(position: number, max: number, min = OFF_DB): number {
  const left = 1 - position / FADER_STEPS
  const db = max - (max - min) * left ** (min > OFF_DB ? taper(max) : 2)
  // `|| 0` turns -0 into 0.
  return Math.max(min, Math.min(max, Math.round(db * 2) / 2)) || 0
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
export function parseLevel(text: string, max: number, min = OFF_DB): number | null {
  const typed = text.trim().replace('−', '-').replace(',', '.')
  const value = typed.toLowerCase() === 'off' ? OFF_DB : Number(typed)
  if (typed === '' || !Number.isFinite(value)) return null
  return Math.max(min, Math.min(max, value))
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
        absent: false,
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
