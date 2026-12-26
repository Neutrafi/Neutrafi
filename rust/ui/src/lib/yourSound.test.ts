import { describe, expect, it } from 'vitest'
import { defaultBand, defaultSettings } from '@/lib/eq'
import type { CorrectionSettings, EqLibraryEntry, GlobalEq, ProfileSummary } from '@/types'
import { presetById } from './target'
import { eqName, isFlat, largestMove, soundCurves, soundTitle, targetName } from './yourSound'

const NO_TARGET = { bassDb: 0, tiltDb: 0, trebleDb: 0, earGainDb: 0 }
const BASS = { ...NO_TARGET, bassDb: 6 }
const flatEq = defaultSettings()

const room: CorrectionSettings = {
  enabled: true,
  source: 'room',
  preampDb: -6,
  bands: [{ ...defaultBand(), frequencyHz: 52, gainDb: -6, q: 4 }],
}
const boost: GlobalEq = {
  ...flatEq,
  parametric: {
    enabled: true,
    bands: [{ ...defaultBand(), frequencyHz: 1000, gainDb: 9, q: 1 }],
  },
}

const profile = (kind: ProfileSummary['kind'], name: string) =>
  ({ id: name, name, kind, meta: '' }) as ProfileSummary

describe('the curves of Home', () => {
  it('draws the filters of the correction', () => {
    const { correction, eq, sum } = soundCurves(flatEq, room, NO_TARGET)
    const largest = largestMove(sum)
    expect(largest?.db).toBeLessThan(-5)
    expect(largest?.hz).toBeGreaterThan(45)
    expect(largest?.hz).toBeLessThan(60)
    expect(correction).toEqual(sum)
    expect(isFlat(eq)).toBe(true)
    expect(largestMove(soundCurves(flatEq, null, NO_TARGET).sum)).toBeNull()
  })

  it('adds the EQ to the correction and still draws each on its own', () => {
    const { correction, eq, sum } = soundCurves(boost, room, NO_TARGET)
    sum.forEach((point, index) =>
      expect(point.db).toBeCloseTo(correction[index].db + eq[index].db, 9),
    )
    expect(largestMove(eq)?.db).toBeGreaterThan(8)
    expect(largestMove(correction)?.db).toBeLessThan(-5)
  })

  it('adds the target where it is a layer of its own', () => {
    expect(soundCurves(flatEq, null, BASS).sum[0].db).toBeCloseTo(6, 0)
    expect(soundCurves(flatEq, { ...room, bands: [] }, BASS).sum[0].db).toBe(0)
  })

  it('counts a filter of one side for that side only', () => {
    const cut = room.bands[0]
    const bands = [
      { ...cut, channel: 'left' as const },
      { ...cut, channel: 'right' as const },
    ]
    // Both speakers play the same 6 dB cut, not a 12 dB one. The chart's points
    // can miss the exact centre of a narrow filter, so this allows 0.5 dB.
    expect(largestMove(soundCurves(flatEq, { ...room, bands }, NO_TARGET).sum)?.db).toBeCloseTo(
      -6,
      0,
    )
  })

  it('marks nothing under 1 dB', () => {
    expect(
      largestMove([
        { hz: 100, db: 0.9 },
        { hz: 200, db: -0.5 },
      ]),
    ).toBeNull()
    expect(
      largestMove([
        { hz: 100, db: 2 },
        { hz: 200, db: -3 },
      ]),
    ).toEqual({ hz: 200, db: -3 })
  })
})

describe('the heading of Home', () => {
  const desk = profile('room', 'Desk')
  const none = profile('flat', 'Flat')

  it('names what shapes the sound, and nothing else', () => {
    expect(soundTitle(desk, null, 'Vocal', soundCurves(boost, room, NO_TARGET))).toEqual({
      name: 'Desk + Vocal',
      layers: 'Room correction and EQ',
    })
    expect(soundTitle(desk, null, 'Flat', soundCurves(flatEq, room, NO_TARGET))).toEqual({
      name: 'Desk',
      layers: 'Room correction',
    })
    expect(
      soundTitle(
        profile('headphone', 'HD 600'),
        'Preference',
        'Flat',
        soundCurves(flatEq, null, BASS),
      ),
    ).toEqual({ name: 'HD 600', layers: 'Headphone correction' })
    expect(soundTitle(none, null, 'Vocal', soundCurves(boost, null, NO_TARGET))).toEqual({
      name: 'Vocal',
      layers: 'EQ only',
    })
    expect(soundTitle(none, null, 'Flat', soundCurves(flatEq, null, NO_TARGET))).toEqual({
      name: 'Nothing to change',
      layers: 'No correction, and the EQ is flat',
    })
  })

  it('names a target that plays without a correction', () => {
    const target = soundTitle(none, 'Preference', 'Flat', soundCurves(flatEq, null, BASS))
    expect(target.name).toBe('Preference target')
    expect(target.layers).toBe('Target only')
    expect(soundTitle(none, 'Preference', 'Vocal', soundCurves(boost, null, BASS)).layers).toBe(
      'Target and EQ',
    )
  })

  it('says when a target is not as it came, and names none that changes nothing', () => {
    const { values } = presetById('bass-forward')
    expect(targetName('bass-forward', values)).toBe('Bass-forward')
    expect(targetName('bass-forward', { ...values, bassDb: 1 })).toBe('Bass-forward (edited)')
    expect(targetName('flat', NO_TARGET)).toBeNull()
    expect(targetName('flat', BASS)).toBe('Flat (edited)')
  })

  it('calls an EQ by its saved name, and an untouched one flat', () => {
    expect(eqName(boost, { name: 'Vocal' } as EqLibraryEntry)).toBe('Vocal')
    expect(eqName(boost, null)).toBe('Untitled EQ')
    expect(eqName(flatEq, null)).toBe('Flat')
  })
})
