import { describe, expect, it } from 'vitest'
import { faderDb, faderPosition, levelText, OFF_DB, panText, parseLevel } from './mixerModel'

describe('mixer levels', () => {
  it('goes from off to the maker’s limit and never above it', () => {
    expect(faderDb(0, 6)).toBe(OFF_DB)
    expect(faderDb(1000, 6)).toBe(6)
    expect(faderDb(faderPosition(0, 6), 6)).toBe(0)
    expect(faderDb(faderPosition(-20, 0), 0)).toBe(-20)
    expect(parseLevel('40', 6)).toBe(6)
    expect(parseLevel('-500', 6)).toBe(OFF_DB)
  })

  it('spreads a fader that adds gain evenly, inside its own limits', () => {
    expect(faderPosition(37.5, 75, 0)).toBe(500)
    expect(faderDb(500, 75, 0)).toBe(37.5)
    expect(faderDb(0, 75, 0)).toBe(0)
    // An attenuator that does not go down to off stays fine near the top.
    expect(faderDb(500, 0, -127)).toBe(-31.5)
    expect(faderDb(0, 0, -127)).toBe(-127)
    expect(parseLevel('off', 75, 0)).toBe(0)
    expect(parseLevel('-300', 0, -127)).toBe(-127)
  })

  it('says unknown and off in words, never a number for them', () => {
    expect(levelText(null)).toBe('Unknown')
    expect(levelText(OFF_DB)).toBe('Off')
    expect(levelText(-12)).toBe('-12 dB')
    expect(parseLevel('off', 0)).toBe(OFF_DB)
    expect(parseLevel('', 0)).toBeNull()
    expect(parseLevel('loud', 0)).toBeNull()
    expect(panText(0.25)).toBe('Left 50 %')
  })
})
