import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { EqWorkspace, type EqWorkspaceProps } from './EqWorkspace'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import * as api from '@/lib/api'
import { defaultBand, defaultSettings, defaultUiState } from '@/lib/eq'
import type { EqImport, EqLibraryEntry, GlobalEq } from '@/types'

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  eqLibraryList: vi.fn(),
}))

/** Opens the library at the name of the EQ. */
async function openLibrary(user = userEvent.setup()) {
  await user.click(screen.getByTitle(/· EQ library$/))
  return screen.getByRole('dialog', { name: 'EQ library' })
}

/** A state with one band, so the page shows the band row and Reset. */
function oneBand() {
  const snapshot = defaultUiState()
  snapshot.settings.parametric.bands = [defaultBand()]
  return snapshot
}

const savedEntry: EqLibraryEntry = {
  id: 'eq-1',
  name: 'Bright night',
  kind: 'my',
  createdAtMs: 0,
  updatedAtMs: 0,
  eq: defaultSettings(),
}

beforeEach(() => {
  vi.mocked(api.eqLibraryList).mockResolvedValue({ entries: [], unreadable: 0 })
})

function renderWorkspace(onReset = vi.fn(), overrides: Partial<EqWorkspaceProps> = {}) {
  const props = {
    snapshot: defaultUiState(),
    canUndo: false,
    canRedo: false,
    onUndo: vi.fn(),
    onRedo: vi.fn(),
    onReset,
    onPreamp: vi.fn(),
    onGraphicBand: vi.fn(),
    onBand: vi.fn(),
    onPreviewBand: vi.fn(),
    onCommitBands: vi.fn(),
    onAddBand: vi.fn(),
    onRemoveBand: vi.fn(),
    onApplyApo: vi.fn(async () => {}),
    onExportApo: vi.fn(async () => ''),
    onLoadEntry: vi.fn(async () => {}),
    onEntry: vi.fn(async () => {}),
    onAudition: vi.fn(async () => {}),
    onSaveHeadphoneProfile: vi.fn(async () => ({})),
    viewSwitch: null,
    onTarget: vi.fn(),
    ...overrides,
  } as unknown as EqWorkspaceProps
  render(
    <AppearanceProvider>
      <EqWorkspace {...props} />
    </AppearanceProvider>,
  )
  return onReset
}

it('says how many saved EQs could not be read', async () => {
  vi.mocked(api.eqLibraryList).mockResolvedValue({ entries: [savedEntry], unreadable: 1 })
  renderWorkspace()
  await openLibrary()
  expect(
    await screen.findByText('1 EQ could not be read. It is damaged or from a newer Neutrafi.'),
  ).toBeInTheDocument()
})

describe('EqWorkspace reset', () => {
  it('asks before it resets the EQ to flat', async () => {
    const user = userEvent.setup()
    const onReset = renderWorkspace(vi.fn(), { snapshot: oneBand() })

    await user.click(screen.getByRole('button', { name: 'Reset' }))
    expect(onReset).not.toHaveBeenCalled()
    expect(screen.getByRole('group', { name: 'Confirm reset' })).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByRole('group', { name: 'Confirm reset' })).not.toBeInTheDocument()
    expect(onReset).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Reset' }))
    await user.click(screen.getByRole('button', { name: 'Reset to flat' }))
    expect(onReset).toHaveBeenCalledTimes(1)
  })

  it('keeps the previous EQ selected when a library entry fails to load', async () => {
    const user = userEvent.setup()
    vi.mocked(api.eqLibraryList).mockResolvedValue({ entries: [savedEntry], unreadable: 0 })
    renderWorkspace(vi.fn(), {
      onLoadEntry: vi.fn(async () => {
        throw new Error('engine refused the EQ')
      }),
    })

    await openLibrary(user)
    await user.click(await screen.findByRole('button', { name: /^Bright night/ }))

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not load Bright night: engine refused the EQ',
    )
    expect(screen.getByRole('heading', { name: 'Untitled EQ' })).toBeInTheDocument()
  })

  it('shows why a saved version could not be played and reverts to edits', async () => {
    const user = userEvent.setup()
    vi.mocked(api.eqLibraryList).mockResolvedValue({ entries: [savedEntry], unreadable: 0 })
    renderWorkspace(vi.fn(), {
      snapshot: { ...defaultUiState(), entryId: savedEntry.id },
      onAudition: vi.fn(async (eq: unknown) => {
        if (eq !== null) throw new Error('audio is busy')
      }),
    })

    await screen.findByRole('heading', { name: 'Bright night' })
    await user.click(screen.getByRole('button', { name: /A · saved/ }))

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not play that version: audio is busy',
    )
    expect(screen.getByRole('button', { name: /B · edits/ })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
  })

  it('shows B again after every edit made while A plays', async () => {
    const user = userEvent.setup()
    vi.mocked(api.eqLibraryList).mockResolvedValue({ entries: [savedEntry], unreadable: 0 })
    const onAudition = vi.fn(async () => {})
    const snapshot = { ...defaultUiState(), entryId: savedEntry.id }
    snapshot.settings.parametric.bands = [defaultBand()]
    renderWorkspace(vi.fn(), { onAudition, snapshot })
    await screen.findByRole('heading', { name: 'Bright night' })

    const saved = screen.getByRole('button', { name: /A · saved/ })
    const expectB = async () => {
      expect(saved).toHaveAttribute('aria-pressed', 'false')
      expect(onAudition).toHaveBeenLastCalledWith(null)
    }
    await user.click(saved)
    expect(saved).toHaveAttribute('aria-pressed', 'true')
    await user.click(screen.getByRole('button', { name: 'Add band' }))
    await expectB()

    await user.click(saved)
    await user.click(screen.getByRole('button', { name: /Remove band/ }))
    await expectB()

    await user.click(screen.getByRole('button', { name: 'Text' }))
    await user.type(screen.getByLabelText('Equalizer APO configuration'), 'Preamp: -3 dB')
    await user.click(saved)
    await user.click(screen.getByRole('button', { name: 'Apply APO' }))
    await expectB()
  })
})

describe('EqWorkspace library state', () => {
  const withBand = (gainDb: number): GlobalEq => {
    const eq = defaultSettings()
    eq.parametric.bands = [{ ...defaultBand(), gainDb }]
    return eq
  }

  it('opens on the entry the backend restored, saved or with unsaved edits', async () => {
    const entry = { ...savedEntry, eq: withBand(-9) }
    vi.mocked(api.eqLibraryList).mockResolvedValue({ entries: [entry], unreadable: 0 })
    const at = (settings: GlobalEq) => ({
      ...defaultUiState(),
      settings,
      stageCount: 1,
      entryId: entry.id,
    })
    renderWorkspace(vi.fn(), { snapshot: at(withBand(-9)) })
    await screen.findByRole('heading', { name: 'Bright night' })
    expect(screen.getByText('1 band · saved')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled()
    expect(screen.getByText('1 stage · curve at 48 kHz')).toBeInTheDocument()
    expect(screen.getByRole('spinbutton', { name: 'Preamp dB' })).toHaveValue(0)
    cleanup()

    renderWorkspace(vi.fn(), { snapshot: at(withBand(-3)) })
    await screen.findByRole('heading', { name: 'Bright night' })
    expect(screen.getByText(/unsaved edits$/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save' })).toBeEnabled()
  })

  it('says what an import as Correction did, and when it doubles the EQ', async () => {
    const eq = withBand(-3)
    vi.spyOn(api, 'eqImportPreview').mockResolvedValue({
      format: 'apo',
      formatLabel: 'Equalizer APO config',
      eq,
      filterCount: 1,
      pointCount: 0,
      maxFilters: 16,
      sha256: 'a'.repeat(64),
      skipped: [],
      changed: [],
      overBudget: false,
      correction: {
        modelName: 'mine',
        source: 'AutoEQ',
        fileSha256: 'a'.repeat(64),
        kind: 'parametric',
        bands: eq.parametric.bands,
        points: [],
        preampDb: 0,
      },
    } as unknown as EqImport)
    const user = userEvent.setup()
    const importAsCorrection = async (settings: GlobalEq) => {
      renderWorkspace(vi.fn(), { snapshot: { ...defaultUiState(), settings } })
      const files = [new File(['Preamp: -3 dB'], 'mine.txt')]
      fireEvent.drop(screen.getByTestId('eq-workspace'), {
        dataTransfer: { types: ['Files'], files },
      })
      await user.click(await screen.findByRole('radio', { name: /Correction for this output/ }))
      await user.click(screen.getByRole('button', { name: 'Import 1 filter' }))
      return screen.findByText(/Set as the correction of this output\./)
    }
    expect(await importAsCorrection(eq)).toHaveTextContent('The same filters also play as your EQ.')
    cleanup()
    expect(await importAsCorrection(withBand(2))).not.toHaveTextContent('The same filters')
  })

  it('says on Graphic that parametric bands play too', async () => {
    renderWorkspace(vi.fn(), { snapshot: { ...defaultUiState(), settings: withBand(-3) } })
    await userEvent.click(screen.getByRole('button', { name: 'Graphic' }))
    expect(screen.getByRole('note')).toHaveTextContent(
      '1 parametric band also plays. These sliders add to it.',
    )
    cleanup()

    renderWorkspace(vi.fn(), { snapshot: { ...defaultUiState(), settings: withBand(0) } })
    await userEvent.click(screen.getByRole('button', { name: 'Graphic' }))
    expect(screen.queryByRole('note')).not.toBeInTheDocument()
  })

  it('moves the focus to the name of the EQ after Save, which is disabled then', async () => {
    const user = userEvent.setup()
    renderWorkspace(vi.fn(), {
      snapshot: { ...defaultUiState(), settings: withBand(-3) },
    })
    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Untitled EQ' })).toHaveFocus())
  })

  it('suggests and sets the preamp that the backend works out from every layer', async () => {
    const onPreamp = vi.fn()
    // A flat EQ: the boost is in the correction or the target.
    renderWorkspace(vi.fn(), {
      onPreamp,
      snapshot: { ...defaultUiState(), suggestedPreampDb: -4.2 },
    })
    expect(screen.getByText('Suggested −4.2 dB')).toBeInTheDocument()
    await userEvent.setup().click(screen.getByRole('button', { name: 'Auto' }))
    expect(onPreamp).toHaveBeenCalledWith(-4.2)
  })

  it('stops playing A when its entry is deleted', async () => {
    const user = userEvent.setup()
    vi.mocked(api.eqLibraryList).mockResolvedValue({ entries: [savedEntry], unreadable: 0 })
    vi.spyOn(api, 'eqLibraryDelete').mockResolvedValue(undefined)
    const onAudition = vi.fn(async () => {})
    const onEntry = vi.fn(async () => {})
    renderWorkspace(vi.fn(), {
      onAudition,
      onEntry,
      snapshot: { ...defaultUiState(), entryId: savedEntry.id },
    })
    await screen.findByRole('heading', { name: 'Bright night' })
    await user.click(screen.getByRole('button', { name: /A · saved/ }))
    await openLibrary(user)
    await user.click(screen.getByRole('button', { name: 'More actions for Bright night' }))
    await user.click(screen.getByRole('menuitem', { name: /Delete/ }))
    await user.click(screen.getByRole('button', { name: 'Delete' }))
    await waitFor(() => expect(onEntry).toHaveBeenCalledWith(null))
    expect(onAudition).toHaveBeenLastCalledWith(null)
  })

  it('ends the drop highlight when the file lands in the open import sheet', async () => {
    renderWorkspace()
    // With nothing saved the graph offers the import.
    await userEvent.click(screen.getByRole('button', { name: 'Import…' }))
    const zone = screen.getByText('Drop an EQ file here')
    const dataTransfer = { types: ['Files'], files: [new File(['Preamp: -3 dB'], 'mine.txt')] }
    fireEvent.dragOver(zone, { dataTransfer })
    fireEvent.drop(zone, { dataTransfer })
    await screen.findByText(/mine\.txt/)
    expect(screen.getByTestId('eq-workspace')).not.toHaveClass('ring-2')
  })
})

describe('EqWorkspace library popover', () => {
  const entries = () => [savedEntry, { ...savedEntry, id: 'eq-2', name: 'Late night' }]

  beforeEach(() => {
    vi.mocked(api.eqLibraryList).mockResolvedValue({ entries: entries(), unreadable: 0 })
  })

  it('takes the focus, searches, and gives the focus back on Escape', async () => {
    const user = userEvent.setup()
    renderWorkspace()
    const library = await openLibrary(user)
    expect(screen.getByRole('searchbox', { name: 'Search EQs' })).toHaveFocus()
    await user.type(screen.getByRole('searchbox'), 'late')
    expect(within(library).getByRole('button', { name: 'Late night' })).toBeInTheDocument()
    expect(within(library).queryByRole('button', { name: 'Bright night' })).not.toBeInTheDocument()

    await user.keyboard('{Escape}')
    expect(screen.queryByRole('dialog', { name: 'EQ library' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Untitled EQ' })).toHaveFocus()
  })

  it('closes only the menu of an entry on the first Escape', async () => {
    const user = userEvent.setup()
    renderWorkspace()
    await openLibrary(user)
    await user.click(await screen.findByRole('button', { name: 'More actions for Late night' }))
    await user.keyboard('{Escape}')
    expect(screen.queryByRole('menu')).not.toBeInTheDocument()
    expect(screen.getByRole('dialog', { name: 'EQ library' })).toBeInTheDocument()
  })

  it('loads an EQ and closes', async () => {
    const user = userEvent.setup()
    const onLoadEntry = vi.fn(async () => {})
    renderWorkspace(vi.fn(), { onLoadEntry })
    await openLibrary(user)
    await user.click(await screen.findByRole('button', { name: 'Late night' }))
    await waitFor(() =>
      expect(onLoadEntry).toHaveBeenCalledWith(savedEntry.eq, 'eq-2', 'Loaded Late night.'),
    )
    expect(screen.queryByRole('dialog', { name: 'EQ library' })).not.toBeInTheDocument()
  })

  it('renames in place', async () => {
    const user = userEvent.setup()
    const rename = vi
      .spyOn(api, 'eqLibraryRename')
      .mockResolvedValue({ ...savedEntry, name: 'Early night' })
    renderWorkspace()
    await openLibrary(user)
    await user.click(await screen.findByRole('button', { name: 'More actions for Bright night' }))
    await user.click(screen.getByRole('menuitem', { name: 'Rename…' }))
    await user.clear(screen.getByRole('textbox', { name: 'New name for Bright night' }))
    await user.keyboard('Early night{Enter}')
    await waitFor(() => expect(rename).toHaveBeenCalledWith('eq-1', 'Early night'))
    expect(await screen.findByRole('button', { name: 'Early night' })).toBeInTheDocument()
    expect(screen.getByRole('dialog', { name: 'EQ library' })).toBeInTheDocument()
  })
})

describe('EqWorkspace band row', () => {
  const threeBands = () => {
    const snapshot = defaultUiState()
    snapshot.settings.parametric.bands = [100, 1000, 5000].map((frequencyHz) => ({
      ...defaultBand(),
      frequencyHz,
    }))
    return snapshot
  }
  const frequency = () => screen.getByRole('spinbutton', { name: 'Frequency (Hz)' })

  it('steps through the bands and stops at the ends', async () => {
    const user = userEvent.setup()
    renderWorkspace(vi.fn(), { snapshot: threeBands() })
    const previous = screen.getByRole('button', { name: 'Previous band' })
    const next = screen.getByRole('button', { name: 'Next band' })
    expect(screen.getByRole('heading', { name: 'Band 1 of 3' })).toBeInTheDocument()
    expect(previous).toHaveAttribute('aria-disabled', 'true')
    await user.click(next)
    await user.click(next)
    expect(screen.getByRole('heading', { name: 'Band 3 of 3' })).toBeInTheDocument()
    expect(frequency()).toHaveValue(5000)
    expect(next).toHaveAttribute('aria-disabled', 'true')
    await user.click(previous)
    expect(frequency()).toHaveValue(1000)
  })

  it('changes and removes the selected band', async () => {
    const user = userEvent.setup()
    const onBand = vi.fn()
    const onRemoveBand = vi.fn()
    renderWorkspace(vi.fn(), { snapshot: threeBands(), onBand, onRemoveBand })
    await user.click(screen.getByRole('button', { name: 'Next band' }))
    await user.clear(frequency())
    await user.type(frequency(), '1200{Enter}')
    expect(onBand).toHaveBeenLastCalledWith(1, { frequencyHz: 1200 })
    await user.click(screen.getByRole('switch', { name: 'Band enabled' }))
    expect(onBand).toHaveBeenLastCalledWith(1, { enabled: false })
    await user.click(screen.getByRole('button', { name: 'Remove band' }))
    expect(onRemoveBand).toHaveBeenCalledWith(1)
  })
})

describe('EqWorkspace first use', () => {
  it('offers the first band, an import and the target presets', async () => {
    const user = userEvent.setup()
    const onAddBand = vi.fn()
    const onTarget = vi.fn()
    renderWorkspace(vi.fn(), { onAddBand, onTarget })
    expect(screen.getByText('Double-click the graph to add your first band.')).toBeInTheDocument()
    expect(screen.queryByTestId('eq-inspector')).not.toBeInTheDocument()
    for (const name of ['Save', 'Reset', 'Export EQ']) {
      expect(screen.getByRole('button', { name })).toBeDisabled()
    }
    await user.click(screen.getByRole('button', { name: /^More bass/ }))
    expect(onTarget).toHaveBeenCalledWith('more-bass')
    await user.click(screen.getByRole('button', { name: 'Add band' }))
    expect(onAddBand).toHaveBeenCalled()
  })

  it('leaves the presets out where the room correction holds the target', () => {
    renderWorkspace(vi.fn(), { onTarget: undefined })
    expect(screen.getByText('Double-click the graph to add your first band.')).toBeInTheDocument()
    expect(screen.queryByText('Or start from a target')).not.toBeInTheDocument()
  })
})
