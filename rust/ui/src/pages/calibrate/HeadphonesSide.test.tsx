import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { OutputViewProvider, useOutputView } from '@/hooks/useOutputView'
import * as api from '@/lib/api'
import * as eqOnline from '@/lib/eqOnlineApi'
import { resetMockBackend } from '@/lib/mock'
import { loadMockConfig, saveMockConfig } from '@/lib/mock/mockConfig'
import { newSound, type OutputEntry } from '@/lib/outputView'
import { makeHeadphoneProfile } from '@/lib/profiles'
import { CalibrateOverview, type HeadphoneActions } from './CalibrateOverview'
import { SIDE_CHOICE_KEY } from './useCalibrateSide'

const synthetic = `Preamp: -6.0 dB
Filter 1: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.700
Filter 2: ON PK Fc 3000 Hz Gain 3.0 dB Q 1.200`

function setSearch(on: boolean) {
  const config = loadMockConfig()
  saveMockConfig({ ...config, eq: { ...config.eq, online_search: on } })
}

beforeEach(() => {
  resetMockBackend()
  setSearch(false)
  window.sessionStorage.removeItem(SIDE_CHOICE_KEY)
})
afterEach(() => vi.restoreAllMocks())

const output = (patch: Partial<OutputEntry> = {}, correction: string | null = null) => ({
  id: 'out-main',
  name: 'Desk DAC',
  kind: 'device' as const,
  connected: true,
  playing: true,
  sound: { ...newSound(), correction },
  ...patch,
})

/** The real mock behind the two actions the app gives the page. */
function actions() {
  const onSaveProfile = vi.fn<HeadphoneActions['onSaveProfile']>((correction, online) =>
    api.profileSave(makeHeadphoneProfile(correction, new Date(), online)),
  )
  const onActivate = vi.fn<HeadphoneActions['onActivate']>((id) =>
    api.profileActivate(id, 'out-main'),
  )
  return { onSaveProfile, onActivate }
}

function Harness({
  shown,
  headphonesAddress = true,
  onSaveProfile,
  onActivate,
}: Omit<HeadphoneActions, 'activeProfileId'> & {
  shown: OutputEntry
  headphonesAddress?: boolean
}) {
  const [active, setActive] = useState<string | null>(shown.sound.correction)
  const base = useOutputView()
  const sound = { ...shown.sound, correction: active }
  return (
    <AppearanceProvider>
      <OutputViewProvider value={{ ...base, shown: { ...shown, sound } }}>
        <button type="button" onClick={() => setActive('studio-room')}>
          Switch away
        </button>
        <CalibrateOverview
          headphonesAddress={headphonesAddress}
          onNavigate={vi.fn()}
          onDiscardDraft={async () => undefined}
          activeProfileId={active}
          onSaveProfile={onSaveProfile}
          onActivate={async (id) => {
            await onActivate(id)
            setActive(id)
          }}
        />
      </OutputViewProvider>
    </AppearanceProvider>
  )
}

function open(shown: OutputEntry = output()) {
  const handlers = actions()
  render(<Harness shown={shown} {...handlers} />)
  return handlers
}

function upload(text: string, name = 'synthetic-parametric.txt') {
  fireEvent.change(screen.getByTestId('headphone-file'), {
    target: { files: [new File([text], name, { type: 'text/plain' })] },
  })
}

const saved = async () =>
  (await api.profileList()).profiles.filter((profile) => profile.kind === 'headphone')

async function search(user: ReturnType<typeof userEvent.setup>, text: string) {
  await user.type(await screen.findByRole('combobox', { name: 'Search headphones' }), text)
  return screen.findByRole('option', { name: /HD 650/ })
}

describe('the side of Calibrate', () => {
  const pressed = (name: string) =>
    expect(screen.getByRole('button', { name })).toHaveAttribute('aria-pressed', 'true')

  it('is Speakers for an output nobody says is a headphone', () => {
    render(<Harness shown={output()} headphonesAddress={false} {...actions()} />)
    pressed('Speakers')
  })

  it('is Headphones for an output with a headphone correction', async () => {
    const correction = await api.headphoneImportText(synthetic, 'HD 600')
    const profile = await api.profileSave(makeHeadphoneProfile(correction))
    render(<Harness shown={output({}, profile.id)} headphonesAddress={false} {...actions()} />)
    await waitFor(() => pressed('Headphones'))
  })

  it('stays Headphones when the correction that opened it is turned off', async () => {
    const correction = await api.headphoneImportText(synthetic, 'HD 600')
    const profile = await api.profileSave(makeHeadphoneProfile(correction))
    const user = userEvent.setup()
    render(<Harness shown={output({}, profile.id)} headphonesAddress={false} {...actions()} />)
    await user.click(await screen.findByRole('button', { name: /^Headphones · HD 600/ }))
    await user.click(await screen.findByRole('button', { name: 'Turn off' }))
    expect(await screen.findByRole('button', { name: 'Use on Desk DAC' })).toBeInTheDocument()
    pressed('Headphones')
  })

  it('is Headphones for an output named after a headphone of the saved list', async () => {
    vi.spyOn(eqOnline, 'eqOnlineMatch').mockResolvedValue({
      id: 'mock-hd-650',
      vendor: 'Sennheiser',
      model: 'HD 650',
      kind: 'overEar',
      corrections: 4,
    })
    render(<Harness shown={output()} headphonesAddress={false} {...actions()} />)
    await waitFor(() => pressed('Headphones'))
  })

  it('keeps the pick of the person until the output changes', async () => {
    const user = userEvent.setup()
    const handlers = actions()
    const view = render(<Harness shown={output()} headphonesAddress={false} {...handlers} />)
    await user.click(screen.getByRole('button', { name: 'Headphones' }))
    pressed('Headphones')
    view.unmount()
    const again = render(<Harness shown={output()} headphonesAddress={false} {...handlers} />)
    pressed('Headphones')
    again.rerender(
      <Harness shown={output({ id: 'out-other' })} headphonesAddress={false} {...handlers} />,
    )
    pressed('Speakers')
  })
})

describe('online search on the Headphones side', () => {
  it('asks for nothing while search is off and turns on by one button', async () => {
    const searching = vi.spyOn(eqOnline, 'eqOnlineSearch')
    const reading = vi.spyOn(eqOnline, 'eqOnlineCorrections')
    const preparing = vi.spyOn(eqOnline, 'eqOnlinePrepare')
    const user = userEvent.setup()
    open()
    expect(await screen.findByText(/Search downloads OPRA's list/)).toHaveTextContent(
      'What you type stays on this computer.',
    )
    expect(screen.queryByRole('combobox')).toBeNull()
    expect(screen.getByText(/Choose a headphone or a file/)).toBeInTheDocument()
    expect(searching).not.toHaveBeenCalled()
    expect(reading).not.toHaveBeenCalled()
    expect(preparing).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Turn on search' }))
    expect(await screen.findByRole('combobox')).toBeInTheDocument()
    expect(screen.getByRole('img', { name: 'OPRA' })).toBeInTheDocument()
    expect(searching).not.toHaveBeenCalled()
    // The list is on its way before the first key.
    expect(preparing).toHaveBeenCalledTimes(1)
  })

  it('says that the list is downloading, until it is there', async () => {
    setSearch(true)
    const [source] = await eqOnline.eqOnlineSources()
    const sources = vi.spyOn(eqOnline, 'eqOnlineSources')
    sources.mockResolvedValue([{ ...source, headphones: null }])
    let finish = () => {}
    vi.spyOn(eqOnline, 'eqOnlinePrepare').mockReturnValue(
      new Promise<void>((resolve) => (finish = resolve)),
    )
    open()
    expect(await screen.findByText('Downloading the headphone list…')).toBeInTheDocument()
    finish()
    await waitFor(() =>
      expect(screen.queryByText('Downloading the headphone list…')).not.toBeInTheDocument(),
    )
  })

  it('takes a result to the correction in use with one click', async () => {
    setSearch(true)
    const searching = vi.spyOn(eqOnline, 'eqOnlineSearch')
    const opening = vi.spyOn(eqOnline, 'eqOnlineOpenLink')
    const user = userEvent.setup()
    const { onSaveProfile, onActivate } = open()

    await search(user, 'hd650')
    // One search after the pause, not one for each key.
    expect(searching).toHaveBeenCalledTimes(1)
    await user.keyboard('{ArrowDown}{Enter}')

    const author = await screen.findByRole('link', { name: 'oratory1990' })
    const source = screen.getAllByRole('link', { name: 'OPRA by Roon' }).at(-1)!
    expect(author.compareDocumentPosition(source)).toBe(Node.DOCUMENT_POSITION_FOLLOWING)
    expect(screen.getByText(/Preset created by/)).toBeInTheDocument()
    expect(screen.getByText(/Distributed by/)).toBeInTheDocument()
    await user.click(author)
    expect(opening).toHaveBeenCalledWith('mock-hd650-harman')
    expect(screen.getByRole('img', { name: 'Headphone correction' })).toBeInTheDocument()
    expect(screen.getByText(/Harman Target · 4 filters/)).toHaveTextContent(
      'the volume drops by 5.8 dB',
    )

    await user.dblClick(screen.getByRole('button', { name: 'Use on Desk DAC' }))
    expect(await screen.findByText('On for Desk DAC')).toBeInTheDocument()
    expect(onSaveProfile).toHaveBeenCalledTimes(1)
    expect(onActivate).toHaveBeenCalledTimes(1)
    const [profile] = await saved()
    expect(await saved()).toHaveLength(1)
    expect(onActivate).toHaveBeenCalledWith(profile.id)
    expect((await api.profileGet(profile.id)).provenance[0].source).toContain('oratory1990')
    expect(screen.getByRole('button', { name: 'Turn off' })).toBeInTheDocument()
  })

  it('offers the other corrections of a headphone', async () => {
    setSearch(true)
    const user = userEvent.setup()
    open()
    await user.click(await search(user, 'hd 650'))
    const chooser = await screen.findByRole('group', { name: 'Correction' })
    expect(within(chooser).getAllByRole('button')[0]).toHaveTextContent('Suggested')
    await user.click(within(chooser).getByRole('button', { name: '2 more…' }))
    const list = screen.getByRole('dialog', { name: 'Corrections for Sennheiser HD 650' })
    await user.click(within(list).getByRole('button', { name: /Measured by crinacle/ }))
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(screen.getByRole('button', { name: 'AutoEQ · crinacle' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
  })

  it('shows the headphone the output is named after once the list is saved', async () => {
    setSearch(true)
    const user = userEvent.setup()
    open(output({ name: 'Sennheiser HD 650' }))
    await search(user, 'hd')
    await user.clear(screen.getByRole('combobox'))
    const row = await screen.findByTestId('connected')
    expect(row).toHaveTextContent('Connected now · 4 corrections fit it')
    await user.click(within(row).getByRole('button', { name: 'Choose' }))
    expect(await screen.findByRole('link', { name: 'oratory1990' })).toBeInTheDocument()
  })

  it('keeps the profile and says so when it cannot be turned on', async () => {
    const user = userEvent.setup()
    const { onActivate } = open()
    onActivate.mockRejectedValueOnce(new Error('the output is gone'))
    upload(synthetic)
    await user.click(await screen.findByRole('button', { name: 'Use on Desk DAC' }))
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Headphones · synthetic-parametric is saved, but it could not be turned on: the output is gone',
    )
    expect(await saved()).toHaveLength(1)
    await user.click(screen.getByRole('button', { name: 'Use on Desk DAC' }))
    expect(await screen.findByText('On for Desk DAC')).toBeInTheDocument()
    expect(await saved()).toHaveLength(1)
  })
})

describe('an own file on the Headphones side', () => {
  it('renders line-numbered import errors', async () => {
    open()
    upload('Filter 1: ON PK Fc nope Hz Gain 3 dB Q 1.0', 'broken.txt')
    const errors = await screen.findByTestId('import-errors')
    expect(errors).toHaveTextContent('Could not import this file')
    expect(errors).toHaveTextContent('Line 1')
    expect(errors).toHaveTextContent('missing or invalid Fc frequency')
    expect(screen.queryByTestId('import-preview')).not.toBeInTheDocument()
  })

  it('states the headphone caps and names the limit in a line error', async () => {
    open()
    expect(screen.getByText('Which files work?').closest('details')).not.toHaveAttribute('open')
    expect(screen.getByText('Boost is limited to +20 dB and cut to −20 dB.')).toBeInTheDocument()
    upload('Filter 1: ON PK Fc 1000 Hz Gain 21.0 dB Q 1.0', 'too-loud.txt')
    const errors = await screen.findByTestId('import-errors')
    expect(errors).toHaveTextContent('Line 1')
    expect(errors).toHaveTextContent('headphone correction range -20..+20 dB')
  })

  it('previews a valid import and saves it under the name the person gave', async () => {
    const user = userEvent.setup()
    const { onSaveProfile } = open()
    upload(synthetic)
    const preview = await screen.findByTestId('import-preview')
    expect(preview).toHaveTextContent('2 parametric bands')
    expect(screen.getByRole('img', { name: 'Imported headphone correction' })).toBeInTheDocument()
    await user.clear(screen.getByLabelText('Model name'))
    await user.type(screen.getByLabelText('Model name'), 'Synthetic Import')
    await user.click(screen.getByRole('button', { name: 'Use on Desk DAC' }))

    expect(await screen.findByText('On for Desk DAC')).toBeInTheDocument()
    expect(await screen.findByTestId('headphone-saved-item')).toHaveTextContent(
      'Headphones · Synthetic ImportOn',
    )
    expect(onSaveProfile).toHaveBeenCalledTimes(1)
    expect(onSaveProfile.mock.calls[0][0]).toMatchObject({
      modelName: 'Synthetic Import',
      kind: 'parametric',
      source: 'synthetic-parametric.txt',
    })
  })

  it('offers it again after another correction took over, without saving twice', async () => {
    const user = userEvent.setup()
    const { onSaveProfile, onActivate } = open()
    upload(synthetic)
    await user.click(await screen.findByRole('button', { name: 'Use on Desk DAC' }))
    expect(await screen.findByText('On for Desk DAC')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Switch away' }))
    await user.click(screen.getByRole('button', { name: 'Use on Desk DAC' }))
    expect(await screen.findByText('On for Desk DAC')).toBeInTheDocument()
    expect(onSaveProfile).toHaveBeenCalledTimes(1)
    expect(onActivate).toHaveBeenCalledTimes(2)
  })

  it.each([
    ['Sennheiser HD 650 ParametricEQ.txt', 'Sennheiser HD 650'],
    ['my-headphones.txt', 'my-headphones'],
  ])('names the model of %s after the headphones', async (file, model) => {
    open()
    upload(synthetic, file)
    await screen.findByTestId('import-preview')
    expect(screen.getByLabelText('Model name')).toHaveValue(model)
  })

  it.each([
    ['curve.txt', 'GraphicEQ: 31 3; 1000 0; 16000 -2'],
    ['curve.csv', '31,3\n1000,0\n16000,-2'],
  ])('says that ten filters follow the curve of %s', async (name, text) => {
    open()
    upload(text, name)
    expect(await screen.findByTestId('import-preview')).toHaveTextContent(
      '3 points of a curve. Ten filters follow it, up to ±20 dB.',
    )
    upload(synthetic)
    await waitFor(() =>
      expect(screen.getByTestId('import-preview')).toHaveTextContent('2 parametric bands'),
    )
    expect(screen.getByTestId('import-preview')).not.toHaveTextContent('Ten filters follow it')
  })

  it('takes pasted text and a dropped file to the same preview', async () => {
    open()
    fireEvent.paste(document.body, { clipboardData: { getData: () => synthetic } })
    expect(await screen.findByTestId('import-preview')).toHaveTextContent('Pasted text')
    expect(screen.getByLabelText('Model name')).toHaveValue('My headphones')

    const file = new File([synthetic], 'dropped.txt', { type: 'text/plain' })
    fireEvent.drop(screen.getByTestId('headphones-side'), {
      dataTransfer: { types: ['Files'], files: [file] },
    })
    await waitFor(() =>
      expect(screen.getByTestId('import-preview')).toHaveTextContent('dropped.txt'),
    )
  })

  it('leaves a paste in a field alone', async () => {
    open()
    upload(synthetic)
    const name = await screen.findByLabelText('Model name')
    const reading = vi.spyOn(api, 'headphoneImportText')
    fireEvent.paste(name, { clipboardData: { getData: () => synthetic } })
    expect(reading).not.toHaveBeenCalled()
  })

  it('asks over-ear or in-ear for a raw measurement and reads it again', async () => {
    const reading = vi.spyOn(api, 'headphoneImportText')
    const user = userEvent.setup()
    open()
    upload('frequency,raw\n20,3\n1000,0\n20000,-2', 'measured.csv')
    const question = await screen.findByRole('group', { name: 'Over-ear or in-ear?' })
    await user.click(within(question).getByRole('button', { name: 'In-ear' }))
    await waitFor(() => expect(reading.mock.calls.at(-1)?.[2]).toBe('inEar'))
    expect(await screen.findByRole('button', { name: 'In-ear' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )

    // The import refuses an empty name, so an empty field sends a stand-in.
    await user.clear(screen.getByLabelText('Model name'))
    await user.click(screen.getByRole('button', { name: 'Over-ear' }))
    await waitFor(() => expect(reading.mock.calls.at(-1)?.[1]).toBe('My headphones'))
  })
})

describe('one measurement read for over-ear and for in-ear', () => {
  it('saves and turns on the one on screen, not the one saved before', async () => {
    const read = api.headphoneImportText
    vi.spyOn(api, 'headphoneImportText').mockImplementation(async (text, name, kind) => {
      const correction = await read(text, name, kind)
      return { ...correction, preampDb: kind === 'inEar' ? -4 : -2 }
    })
    const user = userEvent.setup()
    const { onSaveProfile } = open()
    upload('frequency,raw\n20,3\n1000,0\n20000,-2', 'measured.csv')
    await user.click(await screen.findByRole('button', { name: 'Use on Desk DAC' }))
    expect(await screen.findByText('On for Desk DAC')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'In-ear' }))
    await user.click(await screen.findByRole('button', { name: 'Use on Desk DAC' }))
    expect(await screen.findByText('On for Desk DAC')).toBeInTheDocument()
    expect(onSaveProfile.mock.calls.map(([correction]) => correction.preampDb)).toEqual([-2, -4])

    await user.click(screen.getByRole('button', { name: 'Over-ear' }))
    expect(await screen.findByRole('button', { name: 'Use on Desk DAC' })).toBeInTheDocument()
  })
})

describe('a saved headphone correction', () => {
  it('turns on and off, is renamed and is deleted after a question', async () => {
    const correction = await api.headphoneImportText(synthetic, 'HD 600')
    await api.profileSave(makeHeadphoneProfile(correction))
    const user = userEvent.setup()
    open()

    await user.click(await screen.findByRole('button', { name: 'Headphones · HD 600' }))
    await user.click(await screen.findByRole('button', { name: 'Use on Desk DAC' }))
    expect(await screen.findByText('On for Desk DAC')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Turn off' }))
    expect(await screen.findByRole('button', { name: 'Use on Desk DAC' })).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Rename' }))
    const name = screen.getByLabelText('Name for Headphones · HD 600')
    await user.clear(name)
    await user.type(name, 'Studio cans{Enter}')
    expect(await screen.findByRole('button', { name: 'Studio cans' })).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Delete' }))
    const ask = await screen.findByRole('group', { name: 'Confirm delete' })
    expect(ask).toHaveTextContent('This cannot be undone.')
    expect(await saved()).toHaveLength(1)
    await user.click(within(ask).getByRole('button', { name: 'Delete profile' }))
    await waitFor(() => expect(screen.queryByTestId('headphone-saved-item')).toBeNull())
    expect(screen.queryByText('Your headphones')).toBeNull()
    expect(await saved()).toHaveLength(0)
  })

  it('keeps showing who made a correction from OPRA', async () => {
    const correction = await api.headphoneImportText(synthetic, 'HD 650')
    await api.profileSave(
      makeHeadphoneProfile(correction, new Date(), {
        author: 'oratory1990',
        details: 'Harman Target',
        link: 'https://example.test/hd650.pdf',
        sourceName: 'OPRA by Roon',
        sourceUrl: 'https://github.com/opra-project/OPRA',
        licenceName: 'CC BY-SA 4.0',
        licenceUrl: 'https://creativecommons.org/licenses/by-sa/4.0/',
      }),
    )
    const user = userEvent.setup()
    open()
    await user.click(await screen.findByRole('button', { name: 'Headphones · HD 650' }))
    expect(await screen.findByText('Preset created by oratory1990')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'OPRA by Roon' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'CC BY-SA 4.0' })).toBeInTheDocument()
    expect(screen.getByText(/Harman Target · 2 filters/)).toBeInTheDocument()
  })
})
