import type {
  CorrectionSettings,
  EqLibraryEntry,
  GlobalEq,
  ProfileKind,
  ProfileSummary,
  ResponsePoint,
} from '../types'
import { approximateResponse, defaultSettings, responseFrequencies, sameEq } from './eq'
import { presetById, targetResponseDb, type TargetPresetId, type TargetValues } from './target'

/** What Home draws: the two layers a person sets, and what they make together. */
export interface SoundCurves {
  /** The correction, with the target where that is a layer of its own. */
  correction: ResponsePoint[]
  eq: ResponsePoint[]
  sum: ResponsePoint[]
}

/**
 * What the chain plays while Neutrafi is on: filter responses, not a room
 * measurement. A filter for one side counts for that side only, and a curve is
 * the average of left and right. A room correction is designed to a target of
 * its own, so the target of the output is not in its sound.
 */
export function soundCurves(
  eq: GlobalEq,
  correction: CorrectionSettings | null,
  target: TargetValues,
): SoundCurves {
  const filters: GlobalEq = {
    enabled: true,
    preampDb: 0,
    graphic: { ...eq.graphic, enabled: false },
    parametric: { enabled: true, bands: correction?.bands ?? [] },
  }
  const layer = correction?.source === 'room' ? null : target
  const average = (settings: GlobalEq, hz: number) =>
    (approximateResponse(settings, hz, 'left') + approximateResponse(settings, hz, 'right')) / 2
  const correctionCurve: ResponsePoint[] = []
  const eqCurve: ResponsePoint[] = []
  const sum: ResponsePoint[] = []
  for (const hz of responseFrequencies()) {
    const corrected = average(filters, hz) + (layer ? targetResponseDb(hz, layer) : 0)
    const shaped = average(eq, hz)
    correctionCurve.push({ hz, db: corrected })
    eqCurve.push({ hz, db: shaped })
    sum.push({ hz, db: corrected + shaped })
  }
  return { correction: correctionCurve, eq: eqCurve, sum }
}

/** Whether a curve leaves the sound as it is. */
export function isFlat(points: ResponsePoint[]): boolean {
  return points.every((point) => Math.abs(point.db) < 0.05)
}

/** The largest cut or boost of a curve, or null when it is under 1 dB. */
export function largestMove(points: ResponsePoint[]): ResponsePoint | null {
  let largest: ResponsePoint | null = null
  for (const point of points) {
    if (!largest || Math.abs(point.db) > Math.abs(largest.db)) largest = point
  }
  return largest && Math.abs(largest.db) >= 1 ? largest : null
}

/** What the EQ on screen goes by, as on the EQ tab; an untouched one is flat. */
export function eqName(eq: GlobalEq, saved: EqLibraryEntry | null): string {
  return saved?.name ?? (sameEq(eq, defaultSettings()) ? 'Flat' : 'Untitled EQ')
}

/** What the target of an output goes by, or null while it changes nothing. */
export function targetName(preset: TargetPresetId, values: TargetValues): string | null {
  const { name, values: own } = presetById(preset)
  const keys = ['bassDb', 'tiltDb', 'trebleDb', 'earGainDb'] as const
  if (keys.every((key) => values[key] === 0)) return null
  return keys.every((key) => values[key] === own[key]) ? name : `${name} (edited)`
}

const LAYER: Record<ProfileKind, string> = {
  room: 'Room correction',
  headphone: 'Headphone correction',
  flat: 'Target',
}

/**
 * The heading of Home: the names of what shapes the sound, and which layers
 * those are. "Studio room + Vocal clarity", "Room correction and EQ".
 */
export function soundTitle(
  profile: ProfileSummary,
  target: string | null,
  eq: string,
  curves: SoundCurves,
): { name: string; layers: string } {
  const corrects = profile.kind !== 'flat'
  const base = corrects ? profile.name : isFlat(curves.correction) ? null : `${target} target`
  const layer = LAYER[profile.kind]
  if (isFlat(curves.eq)) {
    return base
      ? { name: base, layers: corrects ? layer : `${layer} only` }
      : { name: 'Nothing to change', layers: 'No correction, and the EQ is flat' }
  }
  return base
    ? { name: `${base} + ${eq}`, layers: `${layer} and EQ` }
    : { name: eq, layers: 'EQ only' }
}
