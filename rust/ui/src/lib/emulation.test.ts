import { describe, expect, it } from 'vitest'
import {
  DEFAULT_COMPARE_SETTINGS,
  IDLE_EMULATION,
  MAX_TRANSLATION_DEVICES,
  TRANSLATION_DEVICES,
  USER_FILE_DEVICE_ID,
  activeTranslationDevice,
  buildCompareReport,
  emulationSummary,
  compareEmulationSettings,
  cycleTranslationDevice,
  toggleTranslationDevice,
  translationEmulationSettings,
} from '@/lib/emulation'

describe('translation device selection', () => {
  it('adds and removes a device', () => {
    const added = toggleTranslationDevice([], 'laptop')
    expect(added.selection).toEqual(['laptop'])
    expect(added.accepted).toBe(true)
    const removed = toggleTranslationDevice(added.selection, 'laptop')
    expect(removed.selection).toEqual([])
    expect(removed.accepted).toBe(true)
  })

  it('caps the selection at four and explains why the fifth was rejected', () => {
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

  it('cycles the active device and wraps', () => {
    const selection = ['laptop', 'phone', 'car']
    expect(activeTranslationDevice(selection, 0)?.id).toBe('laptop')
    expect(cycleTranslationDevice(selection, 2, 1)).toBe(0)
    expect(cycleTranslationDevice(selection, 0, -1)).toBe(2)
    expect(activeTranslationDevice([], 0)).toBeNull()
  })

  it('keeps built-in provenance as an original approximation', () => {
    for (const device of TRANSLATION_DEVICES.filter((d) => d.kind === 'built-in')) {
      expect(device.detail).toBe('Our own approximation, not a measured device.')
    }
  })
})

describe('translation check settings', () => {
  const phone = TRANSLATION_DEVICES.find((device) => device.id === 'phone') ?? null
  const file = TRANSLATION_DEVICES.find((device) => device.id === USER_FILE_DEVICE_ID) ?? null

  it('plays a built-in by id with the offset', () => {
    expect(translationEmulationSettings(phone, -2, null)).toEqual({
      mix: 'stereo',
      offsetDb: -2,
      device: { kind: 'builtIn', id: 'phone' },
    })
  })

  it('plays the user file only once one is chosen', () => {
    expect(translationEmulationSettings(file, 0, null)).toEqual(IDLE_EMULATION)
    expect(translationEmulationSettings(file, 1, { name: 'a.txt', text: 'Preamp: -1 dB' })).toEqual({
      mix: 'stereo',
      offsetDb: 1,
      device: { kind: 'file', name: 'a.txt', text: 'Preamp: -1 dB' },
    })
  })

  it('is the plain path with nothing selected', () => {
    expect(translationEmulationSettings(null, 3, null)).toEqual(IDLE_EMULATION)
  })
})

describe('compare check settings', () => {
  it('maps mono, solo and reference level onto the stage', () => {
    expect(compareEmulationSettings(DEFAULT_COMPARE_SETTINGS)).toEqual(IDLE_EMULATION)
    expect(compareEmulationSettings({ ...DEFAULT_COMPARE_SETTINGS, mono: true }).mix).toBe('mono')
    expect(
      compareEmulationSettings({ ...DEFAULT_COMPARE_SETTINGS, mono: true, solo: 'right' }).mix,
    ).toBe('right')
    expect(
      compareEmulationSettings({ ...DEFAULT_COMPARE_SETTINGS, referenceLevel: true, referenceDb: -12 })
        .offsetDb,
    ).toBe(-12)
  })

  it('summarises an active override for the header pill', () => {
    expect(emulationSummary(IDLE_EMULATION)).toBeNull()
    expect(emulationSummary({ mix: 'left', offsetDb: -6, device: null })).toBe(
      'Emulation · Solo L · -6.0 dB',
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

describe('compare report', () => {
  it('includes settings and the note but no audio metadata', () => {
    const report = buildCompareReport({
      mono: true,
      solo: 'left',
      referenceLevel: true,
      referenceDb: -10,
      note: 'Bass is tighter',
    })
    const text = report.lines.join('\n')
    expect(text).toContain('Mono: on')
    expect(text).toContain('Solo: Left')
    expect(text).toContain('-10.0 dB (relative)')
    expect(text).toContain('Bass is tighter')
    expect(text).not.toContain('Track name')
  })
})
