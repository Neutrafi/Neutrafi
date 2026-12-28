import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import type { OnlineCorrection, OnlineHit, OnlineSource } from '../eqOnlineApi'
import { mockInvoke } from './index'
import { loadMockConfig, saveMockConfig } from './mockConfig'

function setSearch(on: boolean) {
  const config = loadMockConfig()
  saveMockConfig({ ...config, eq: { ...config.eq, online_search: on } })
}

describe('browser mock online search', () => {
  beforeEach(() => setSearch(false))
  afterEach(() => setSearch(false))

  it('refuses search and corrections while search is off', async () => {
    await expect(
      mockInvoke('eq_online_search', { sourceId: 'opra', query: 'hd 650' }),
    ).rejects.toMatchObject({ code: 'eq.online.off' })
    await expect(
      mockInvoke('eq_online_corrections', { sourceId: 'opra', headphoneId: 'mock-hd-650' }),
    ).rejects.toMatchObject({ code: 'eq.online.off' })
  })

  it('finds invented headphones and ordered corrections', async () => {
    setSearch(true)
    const sources = await mockInvoke<OnlineSource[]>('eq_online_sources')
    expect(sources[0]).toMatchObject({
      id: 'opra',
      name: 'OPRA by Roon',
      licenceName: 'CC BY-SA 4.0',
    })
    const hits = await mockInvoke<OnlineHit[]>('eq_online_search', {
      sourceId: 'opra',
      query: 'hd 650',
    })
    expect(hits.map((hit) => hit.model)).toContain('HD 650')
    expect(hits.find((hit) => hit.model === 'HD 650')?.corrections).toBe(4)

    const corrections = await mockInvoke<OnlineCorrection[]>('eq_online_corrections', {
      sourceId: 'opra',
      headphoneId: 'mock-hd-650',
    })
    expect(corrections.map((item) => item.details)).toEqual([
      'Harman Target',
      'Harman Target • 10 Band Graphic EQ',
      'Measured by oratory1990',
      'Measured by crinacle',
    ])
    expect(corrections[0].correction.source).toBe('oratory1990 · OPRA')
    expect(corrections[0].preview.format).toBe('autoEq')
    expect(corrections[0].preview.correction?.source).toBe('oratory1990 · OPRA')

    const match = await mockInvoke<OnlineHit | null>('eq_online_match', {
      sourceId: 'opra',
      deviceName: 'Sennheiser HD 650 (USB)',
    })
    expect(match?.id).toBe('mock-hd-650')
    expect(await mockInvoke('eq_online_match', { sourceId: 'opra', deviceName: 'HD 6' })).toBeNull()
  })
})
