import { describe, expect, it } from 'vitest'
import {
  DEFAULT_MARKS,
  IDLE_CONTROLS,
  IDLE_EMULATION,
  MAX_TRANSLATION_DEVICES,
  TRANSLATION_DEVICES,
  USER_FILE_DEVICE_ID,
  buildEmulationReport,
  emulationSettings,
  emulationSummary,
  stepDevice,
  toggleTranslationDevice,
  type EmulationControls,
} from '@/lib/emulation'

const controls = (patch: Partial<EmulationControls>): EmulationControls => ({
  ...IDLE_CONTROLS,
  ...patch,
})

describe('the marked devices', () => {
  it('adds and removes a device', () => {
    const added = toggleTranslationDevice([], 'laptop')
    expect(added.selection).toEqual(['laptop'])
    expect(added.accepted).toBe(true)
    const removed = toggleTranslationDevice(added.selection, 'laptop')
    expect(removed.selection).toEqual([])
    expect(removed.accepted).toBe(true)
  })

  it('caps the marks at four and explains why the fifth was rejected', () => {
    let selection: string[] = []
    for (const device of TRANSLATION_DEVICES.slice(0, MAX_TRANSLATION_DEVICES)) {
      const result = toggleTranslationDevice(selection, device.id)
      expect(result.accepted).toBe(true)
      selection = result.selection
    }
    expect(selection).toHaveLength(MAX_TRANSLATION_DEVICES)
    const rejected = toggleTranslationDevice(selection, 'club')
    expect(rejected.accepted).toBe(false)
    expect(rejected.selection).toEqual(selection)
    expect(rejected.message).toContain('Up to 4 devices')
  })

  it('ignores unknown devices', () => {
    const result = toggleTranslationDevice(['laptop'], 'nope')
    expect(result.accepted).toBe(false)
    expect(result.selection).toEqual(['laptop'])
  })

  it('starts with laptop, phone, car and TV bar', () => {
    expect(DEFAULT_MARKS).toEqual(['laptop', 'phone', 'car', 'tv'])
  })

  it('goes through the marked devices in the order of the list and wraps', () => {
    const marks = ['car', 'laptop', 'phone']
    expect(stepDevice(marks, 'laptop', 1)).toBe('phone')
    expect(stepDevice(marks, 'car', 1)).toBe('laptop')
    expect(stepDevice(marks, 'laptop', -1)).toBe('car')
    expect(stepDevice([], 'car', 1)).toBeNull()
  })

  it('starts at an end of the round from a device outside it', () => {
    expect(stepDevice(['phone', 'tv'], 'club', 1)).toBe('phone')
    expect(stepDevice(['phone', 'tv'], null, 1)).toBe('phone')
    expect(stepDevice(['phone', 'tv'], null, -1)).toBe('tv')
  })
})

describe('the settings for the stage', () => {
  it('changes nothing while nothing is chosen', () => {
    expect(emulationSettings(IDLE_CONTROLS)).toEqual(IDLE_EMULATION)
    expect(emulationSettings(controls({ levelDb: 3 }))).toEqual(IDLE_EMULATION)
  })

  it('puts the device, mono and the reference level into one object', () => {
    expect(
      emulationSettings(controls({ device: 'car', mono: true, reference: true, levelDb: 2 })),
    ).toEqual({ mix: 'mono', offsetDb: -8, device: { kind: 'builtIn', id: 'car' } })
  })

  it('lets solo win over mono', () => {
    expect(emulationSettings(controls({ mono: true, solo: 'right' })).mix).toBe('right')
  })

  it('keeps the level sum inside the limits of the engine', () => {
    const low = controls({ device: 'car', reference: true, referenceDb: -40, levelDb: -6 })
    expect(emulationSettings(low).offsetDb).toBe(-40)
    expect(emulationSettings(controls({ device: 'car', levelDb: 6 })).offsetDb).toBe(6)
    expect(emulationSettings(controls({ device: 'car', levelDb: 9 })).offsetDb).toBe(6)
  })

  it('plays the user file only once one is chosen', () => {
    expect(emulationSettings(controls({ device: USER_FILE_DEVICE_ID }))).toEqual(IDLE_EMULATION)
    const file = { name: 'a.txt', text: 'Preamp: -1 dB' }
    expect(emulationSettings(controls({ device: USER_FILE_DEVICE_ID, file })).device).toEqual({
      kind: 'file',
      ...file,
    })
  })
})

describe('the header pill', () => {
  it('summarises an active override', () => {
    expect(emulationSummary(IDLE_EMULATION)).toBeNull()
    expect(emulationSummary({ mix: 'left', offsetDb: -6, device: null })).toBe(
      'Emulation · Solo L · −6.0 dB',
    )
    expect(
      emulationSummary({ mix: 'stereo', offsetDb: 0, device: { kind: 'builtIn', id: 'club' } }),
    ).toBe('Emulation · Club PA')
    expect(
      emulationSummary({
        mix: 'mono',
        offsetDb: 0,
        device: { kind: 'file', name: 'tv.txt', text: '' },
      }),
    ).toBe('Emulation · tv.txt · Mono')
  })
})

describe('the report', () => {
  it('names the device and its level, the settings and the note, and no audio metadata', () => {
    const text = buildEmulationReport(
      controls({ device: 'car', levelDb: 1.5, solo: 'left', reference: true }),
      'Bass is tighter',
    )
    expect(text).toContain('Device: Car')
    expect(text).toContain('Emulation level: +1.5 dB')
    expect(text).toContain('Solo: Left')
    expect(text).toContain('−10.0 dB (relative)')
    expect(text).toContain('Bass is tighter')
    expect(text).not.toContain('Track name')
  })
})
