import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getConfig, setConfigSection } from '@/lib/configApi'
import type { ConfigSnapshot } from '@/lib/configTypes'
import { defaultSettings } from '@/lib/eq'
import * as online from '@/lib/eqOnlineApi'
import { hostOpenUrl } from '@/lib/hostApi'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { ImportSheet } from './ImportSheet'
import { OnlineSearch } from './OnlineSearch'

vi.mock('@/lib/configApi', () => ({
  getConfig: vi.fn(),
  setConfigSection: vi.fn(),
  subscribeConfigChanges: vi.fn(async () => () => {}),
}))
vi.mock('@/lib/hostApi', () => ({ hostOpenUrl: vi.fn() }))
vi.mock('@/lib/eqOnlineApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/eqOnlineApi')>()
  return {
    ...actual,
    eqOnlineSources: vi.fn(),
    eqOnlinePrepare: vi.fn(),
    eqOnlineSearch: vi.fn(),
    eqOnlineCorrections: vi.fn(),
  }
})

function snapshot(onlineSearch: boolean): ConfigSnapshot {
  return { config: { eq: { online_search: onlineSearch } } } as unknown as ConfigSnapshot
}

const opra: online.OnlineSource = {
  id: 'opra',
  name: 'OPRA by Roon',
  homepage: 'https://github.com/opra-project/OPRA',
  description:
    'OPRA is an open, community-maintained directory of headphones and corrections for them.',
  licenceName: 'CC BY-SA 4.0',
  licenceUrl: 'https://creativecommons.org/licenses/by-sa/4.0/',
  headphones: 3,
}

const correction: online.OnlineCorrection = {
  id: 'c1',
  author: 'oratory1990',
  details: 'Harman Target',
  link: 'https://example.test/harman.pdf',
  correction: {
    modelName: 'Sennheiser HD 650',
    source: 'oratory1990 · OPRA',
    fileSha256: 'a'.repeat(64),
    kind: 'parametric',
    bands: [
      {
        enabled: true,
        kind: 'lowShelf',
        frequencyHz: 105,
        gainDb: 5.5,
        q: 0.71,
        channel: 'both',
      },
      {
        enabled: true,
        kind: 'peaking',
        frequencyHz: 1900,
        gainDb: -3.2,
        q: 1.8,
        channel: 'both',
      },
    ],
    points: [],
    preampDb: -5.5,
  },
  preview: { filterCount: 2 } as online.OnlineCorrection['preview'],
}

const flatPreview: online.OnlineCorrection['preview'] = {
  format: 'autoEq',
  formatLabel: 'AutoEQ ParametricEQ',
  sha256: 'a'.repeat(64),
  eq: defaultSettings(),
  filterCount: 1,
  pointCount: 0,
  maxFilters: 16,
  overBudget: false,
  skipped: [],
  changed: [],
  correction: correction.correction,
  measured: false,
  correctionError: null,
}

describe('OnlineSearch', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(online.eqOnlineSources).mockResolvedValue([opra])
    vi.mocked(online.eqOnlinePrepare).mockResolvedValue(undefined)
    vi.mocked(getConfig).mockResolvedValue(snapshot(false))
    vi.mocked(setConfigSection).mockResolvedValue(snapshot(true))
    vi.mocked(hostOpenUrl).mockResolvedValue(undefined)
  })

  it('says what turning search on does and offers the switch right there', async () => {
    render(<OnlineSearch onChoose={vi.fn()} />)
    expect(
      await screen.findByText(
        "Search downloads OPRA's list (about 1.6 MB) from opra.roonlabs.net. What you type stays on this computer.",
      ),
    ).toBeInTheDocument()
    expect(screen.queryByRole('search')).not.toBeInTheDocument()
    expect(online.eqOnlinePrepare).not.toHaveBeenCalled()
    fireEvent.click(screen.getByTestId('online-search-inline-switch'))
    await waitFor(() => expect(online.eqOnlinePrepare).toHaveBeenCalledWith('opra'))
    await waitFor(() =>
      expect(setConfigSection).toHaveBeenCalledWith('eq', { online_search: true }),
    )
    expect(await screen.findByRole('search')).toBeInTheDocument()
  })

  it('searches OPRA, picks a correction and hands it to the preview with attribution', async () => {
    vi.mocked(getConfig).mockResolvedValue(snapshot(true))
    vi.mocked(online.eqOnlineSearch).mockResolvedValue([
      {
        id: 'hd650',
        vendor: 'Sennheiser',
        model: 'HD 650',
        kind: 'overEar',
        corrections: 2,
      },
    ])
    vi.mocked(online.eqOnlineCorrections).mockResolvedValue([
      correction,
      {
        ...correction,
        id: 'c2',
        author: 'AutoEQ',
        details: 'Measured by oratory1990',
        link: null,
        preview: { filterCount: 3 } as online.OnlineCorrection['preview'],
      },
    ])
    const onChoose = vi.fn()
    render(<OnlineSearch onChoose={onChoose} />)

    fireEvent.change(await screen.findByRole('textbox', { name: 'Headphone name' }), {
      target: { value: 'hd 650' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Search' }))
    expect(await screen.findByRole('list', { name: 'Search results' })).toBeInTheDocument()
    expect(online.eqOnlineSearch).toHaveBeenCalledWith('opra', 'hd 650')

    // Source attribution sits under the results.
    const sourceLink = screen.getByRole('link', { name: 'OPRA by Roon' })
    expect(sourceLink).toHaveAttribute('href', 'https://github.com/opra-project/OPRA')
    expect(screen.getByText(/OPRA is an open, community-maintained directory/)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'CC BY-SA 4.0' })).toHaveAttribute(
      'href',
      'https://creativecommons.org/licenses/by-sa/4.0/',
    )

    fireEvent.click(screen.getByRole('link', { name: 'CC BY-SA 4.0' }))
    expect(hostOpenUrl).toHaveBeenCalledWith('https://creativecommons.org/licenses/by-sa/4.0/')

    fireEvent.click(screen.getByRole('button', { name: 'Sennheiser HD 650' }))
    const corrections = await screen.findByRole('list', { name: 'Corrections' })
    expect(corrections).toBeInTheDocument()
    expect(online.eqOnlineCorrections).toHaveBeenCalledWith('opra', 'hd650')
    expect(screen.getByText('Suggested')).toBeInTheDocument()
    expect(screen.getByText('oratory1990').tagName).toBe('STRONG')
    expect(screen.getByText('Harman Target')).toBeInTheDocument()

    const previewButton = screen.getByRole('button', { name: 'Preview' })
    expect(previewButton).toBeDisabled()
    const second = screen.getByText('Measured by oratory1990').closest('button')
    expect(second).not.toBeNull()
    fireEvent.click(second as HTMLButtonElement)
    expect(previewButton).toBeEnabled()
    fireEvent.click(previewButton)

    // The backend's preview is handed on as it is.
    expect(onChoose).toHaveBeenCalledExactlyOnceWith(
      'Sennheiser HD 650.txt',
      { filterCount: 3 },
      {
        author: 'AutoEQ',
        details: 'Measured by oratory1990',
        link: null,
        sourceName: 'OPRA by Roon',
        sourceUrl: 'https://github.com/opra-project/OPRA',
        licenceName: 'CC BY-SA 4.0',
        licenceUrl: 'https://creativecommons.org/licenses/by-sa/4.0/',
      },
    )
  })
  it('opens the preview in the import sheet with the author first and keeps the credit', async () => {
    vi.mocked(getConfig).mockResolvedValue(snapshot(true))
    vi.mocked(online.eqOnlineSearch).mockResolvedValue([
      { id: 'hd650', vendor: 'Sennheiser', model: 'HD 650', kind: 'overEar', corrections: 1 },
    ])
    vi.mocked(online.eqOnlineCorrections).mockResolvedValue([
      { ...correction, preview: flatPreview },
    ])
    const onImport = vi.fn().mockResolvedValue(undefined)
    render(<ImportSheet initial={null} onClose={vi.fn()} onImport={onImport} />, {
      wrapper: AppearanceProvider,
    })

    fireEvent.change(await screen.findByRole('textbox', { name: 'Headphone name' }), {
      target: { value: 'hd 650' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Search' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Sennheiser HD 650' }))
    fireEvent.click(await screen.findByRole('button', { name: /Harman Target/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Preview' }))

    expect(screen.getByText('oratory1990').tagName).toBe('STRONG')
    expect(screen.getByText(/· Harman Target · OPRA by Roon/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Import 1 filter' }))
    await waitFor(() => expect(onImport).toHaveBeenCalledTimes(1))
    expect(onImport.mock.calls[0]?.[0]).toMatchObject({
      preview: flatPreview,
      source: { origin: 'online', online: { author: 'oratory1990', sourceName: 'OPRA by Roon' } },
    })
  })
})
