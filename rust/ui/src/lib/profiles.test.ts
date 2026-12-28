import { describe, expect, it } from 'vitest'
import type { OnlineAttribution } from './eqOnlineApi'
import { makeHeadphoneProfile } from './profiles'

describe('makeHeadphoneProfile', () => {
  it('adds no target of its own to an imported correction', () => {
    const profile = makeHeadphoneProfile({
      modelName: 'My HD 600',
      source: 'ParametricEQ.txt',
      fileSha256: 'a'.repeat(64),
      kind: 'parametric',
      bands: [],
      points: [],
      preampDb: -6.2,
    })
    // The app plays the Target of the output; the plug-in would play this one.
    expect(profile.eq.target).toEqual({
      preset: 'flat',
      params: { bassDb: 0, tiltDbAt20k: 0, trebleDb: 0 },
      shape: { earGainDb: 0 },
    })
  })

  it('keeps OPRA author, details, project and licence provenance in the saved profile', () => {
    const online: OnlineAttribution = {
      author: 'oratory1990',
      details: 'Harman Target',
      link: 'https://example.test/harman.pdf',
      sourceName: 'OPRA by Roon',
      sourceUrl: 'https://github.com/opra-project/OPRA',
      licenceName: 'CC BY-SA 4.0',
      licenceUrl: 'https://creativecommons.org/licenses/by-sa/4.0/',
    }
    const profile = makeHeadphoneProfile(
      {
        modelName: 'Sennheiser HD 650',
        source: 'oratory1990 · OPRA',
        fileSha256: 'b'.repeat(64),
        kind: 'parametric',
        bands: [],
        points: [],
        preampDb: -5.5,
      },
      new Date('2026-12-28T00:00:00Z'),
      online,
    )
    expect(profile.correction).toMatchObject({ mode: 'headphone', source: 'oratory1990 · OPRA' })
    expect(profile.provenance).toHaveLength(1)
    const text = JSON.stringify(profile)
    for (const part of [
      'oratory1990',
      'Harman Target',
      'OPRA by Roon',
      'https://github.com/opra-project/OPRA',
      'https://example.test/harman.pdf',
      'CC BY-SA 4.0',
      'https://creativecommons.org/licenses/by-sa/4.0/',
      'Neutrafi converted',
      '2026-12-28T00:00:00.000Z',
      'b'.repeat(64),
    ]) {
      expect(text).toContain(part)
    }
  })
})
