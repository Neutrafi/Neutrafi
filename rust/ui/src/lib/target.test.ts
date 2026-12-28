import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import {
  DEFAULT_TARGET_VALUES,
  TARGET_PRESETS,
  presetById,
  roomTargetValues,
  targetResponseDb,
  targetResponsePoints,
} from './target'

interface PresetFixture {
  name: string
  bassDb: number
  tiltDb: number
  trebleDb: number
  earGainDb: number
}

describe('headphone target', () => {
  it('is exactly 0 dB at 1 kHz for every preset', () => {
    for (const preset of TARGET_PRESETS) {
      expect(targetResponseDb(1000, preset.values)).toBeCloseTo(0, 5)
    }
  })

  it('is flat by default', () => {
    expect(DEFAULT_TARGET_VALUES).toEqual({ bassDb: 0, tiltDb: 0, trebleDb: 0, earGainDb: 0 })
    const values = presetById('flat').values
    for (const hz of [20, 50, 100, 1000, 10000, 20000]) {
      expect(Math.abs(targetResponseDb(hz, values))).toBeLessThan(0.01)
    }
  })

  it('adds 5 dB of bass for More bass and takes 2 dB for Less bass', () => {
    const more = presetById('more-bass').values
    const less = presetById('less-bass').values
    expect(targetResponseDb(50, more)).toBeGreaterThan(4)
    expect(targetResponseDb(50, less)).toBeLessThan(-1)
  })

  it('does not apply the tilt below 1 kHz', () => {
    const values = { bassDb: 0, tiltDb: -6, trebleDb: 0, earGainDb: 0 }
    const withoutTilt = { ...values, tiltDb: 0 }
    for (const hz of [20, 50, 100, 200, 400]) {
      expect(
        Math.abs(targetResponseDb(hz, values) - targetResponseDb(hz, withoutTilt)),
      ).toBeLessThan(0.3)
    }
  })

  it('keeps the ear-gain bell for a saved target that sets it', () => {
    const values = { bassDb: 0, tiltDb: 0, trebleDb: 0, earGainDb: 4 }
    expect(targetResponseDb(3000, values)).toBeGreaterThan(
      targetResponseDb(3000, { ...values, earGainDb: 0 }),
    )
  })

  it('produces a sorted log-spaced point list', () => {
    const points = targetResponsePoints()
    expect(points.length).toBeGreaterThan(20)
    expect(points[0].hz).toBe(20)
    expect(points[points.length - 1].hz).toBe(20000)
    for (let index = 1; index < points.length; index += 1) {
      expect(points[index].hz).toBeGreaterThan(points[index - 1].hz)
    }
  })

  it('ships three presets in order, Flat first', () => {
    expect(TARGET_PRESETS.map((preset) => preset.name)).toEqual(['Flat', 'More bass', 'Less bass'])
    expect(TARGET_PRESETS.map((preset) => preset.description)).toEqual([
      'The correction as it is. The default.',
      '5 dB more bass, for a fuller sound.',
      '2 dB less bass, for a leaner sound.',
    ])
  })

  it('matches the preset values of Rust params.rs', () => {
    const fixture = JSON.parse(
      readFileSync(join(__dirname, '..', '..', '..', 'fixtures', 'target-presets.json'), 'utf8'),
    ) as PresetFixture[]
    const values = TARGET_PRESETS.map((preset) => ({ name: preset.name, ...preset.values }))
    expect(values).toEqual(fixture)
  })
})

describe('roomTargetValues', () => {
  it('keeps the sliders and drops the ear-gain bell', () => {
    const values = presetById('more-bass').values
    const room = roomTargetValues(values)
    expect(room.bassDb).toBe(values.bassDb)
    expect(room.tiltDb).toBe(values.tiltDb)
    expect(room.trebleDb).toBe(values.trebleDb)
    expect(room.earGainDb).toBe(0)
  })

  it('sits more than 2 dB below the headphone target at 3 kHz', () => {
    const values = { ...presetById('more-bass').values, earGainDb: 4 }
    expect(
      targetResponseDb(3000, values) - targetResponseDb(3000, roomTargetValues(values)),
    ).toBeGreaterThan(2)
  })
})

describe('target curve against Rust', () => {
  // Printed by `nf_target::sample_with_shape` (rust/crates/nf-target/src/response.rs),
  // which computes the target you hear. Run it again when its shelves change.
  const HZ = [20, 40, 61, 100, 200, 500, 1000, 2000, 3000, 5000, 8000, 10000]
  it.each([
    [
      'bass',
      { bassDb: 12, tiltDb: 0, trebleDb: 0, earGainDb: 0 },
      [11.98, 11.67, 10.5, 6.5, 1.06, 0.03, 0, 0, 0, 0, 0, 0],
    ],
    [
      'tilt',
      { bassDb: 0, tiltDb: -6, trebleDb: 0, earGainDb: 0 },
      [0, 0, 0, 0, 0, 0, 0, -1.76, -4.23, -5.53, -5.83, -5.9],
    ],
    [
      'treble',
      { bassDb: 0, tiltDb: 0, trebleDb: 3, earGainDb: 0 },
      [0, 0, 0, 0, 0, 0, 0, 0, 0.02, 0.18, 0.88, 1.5],
    ],
    [
      'bass, tilt and ear gain',
      { bassDb: 6, tiltDb: -6, trebleDb: 0, earGainDb: 4 },
      [5.99, 5.87, 5.35, 3.28, 0.45, 0.01, 0, 0.18, -0.83, -4.06, -5.66, -6.02],
    ],
  ])('draws the %s curve that Rust plays', (_name, values, expected) => {
    HZ.forEach((hz, index) => {
      const error = Math.abs(targetResponseDb(hz, values) - expected[index])
      expect(error, `${hz} Hz`).toBeLessThan(0.15)
    })
  })
})
