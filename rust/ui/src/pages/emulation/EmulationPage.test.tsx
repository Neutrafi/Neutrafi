import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import App from '@/App'
import * as api from '@/lib/api'
import { resetMockBackend } from '@/lib/mock'
import { emitMockCorrection } from '@/lib/mock/mockEvents'
import { EMULATION_NOTE_KEY } from './NotePanel'

async function openEmulation() {
  render(<App />)
  fireEvent.click(await screen.findByRole('tab', { name: 'Emulation' }))
  // Stage controls are on once the audio state is known.
  await waitFor(() => expect(row('Car')).toBeEnabled())
}

async function stage() {
  return (await api.emulationGet()).settings
}

/** The row button of a device; the mark beside it is a checkbox. */
function row(name: string) {
  return within(screen.getByRole('group', { name: 'Devices' })).getByRole('button', { name })
}

function mark(name: string) {
  return screen.getByRole('checkbox', { name: `Include ${name} in Prev and Next` })
}

const device = (id: string) => ({ kind: 'builtIn', id })

const status = () => screen.getByTestId('emulation-status')

const button = (name: string) => screen.getByRole('button', { name })

const leave = () => fireEvent.click(screen.getByRole('tab', { name: 'Home' }))

async function plays(id: string) {
  await waitFor(async () => expect((await stage()).device).toEqual(device(id)))
}

const filterFile = () => screen.getByTestId('emulation-file')

const goodFile = () => new File(['Filter 1: ON PK Fc 1000 Hz Gain 3 dB Q 1\n'], 'speaker.txt')

describe('Emulation tab', () => {
  beforeEach(async () => {
    resetMockBackend()
    localStorage.removeItem(EMULATION_NOTE_KEY)
    window.history.replaceState(null, '', '/')
    await api.startAudio()
  })

  it('opens on your sound and changes nothing', async () => {
    await openEmulation()
    expect(row('Your sound')).toHaveAttribute('aria-pressed', 'true')
    expect((await api.emulationGet()).active).toBe(false)
    expect(status()).toHaveTextContent(/You hear your sound on .+\./)
    expect(status()).not.toHaveTextContent('Ends when you leave Emulation.')
    expect(button('Reset level')).toBeDisabled()
    expect(screen.getByRole('slider', { name: 'Emulation level' })).toHaveAttribute('data-disabled')
  })

  it('plays a device with one click and leaves the marks as they were', async () => {
    await openEmulation()
    expect(mark('Club PA')).not.toBeChecked()
    fireEvent.click(row('Club PA'))
    await plays('club')
    expect(row('Club PA')).toHaveAttribute('aria-pressed', 'true')
    expect(mark('Club PA')).not.toBeChecked()
    expect(screen.getByRole('heading', { level: 2, name: 'Club PA' })).toBeVisible()
    expect(screen.getByText(/not a measured device/)).toBeVisible()
    expect(screen.getByTestId('emulation-badge')).toHaveTextContent('Emulation · Club PA')
    expect(status()).toHaveTextContent(/You hear Club PA on .+Ends when you leave Emulation\./)

    fireEvent.click(row('Your sound'))
    await waitFor(async () => expect((await api.emulationGet()).active).toBe(false))
  })

  it('marks up to four devices and says why a fifth is refused', async () => {
    await openEmulation()
    for (const name of ['Laptop', 'Phone', 'Car', 'TV bar']) expect(mark(name)).toBeChecked()
    expect(screen.getByText('4 of 4 picked')).toBeVisible()

    fireEvent.click(mark('Earbuds'))
    expect(screen.getByText('Up to 4 devices at once. Deselect one first.')).toBeVisible()
    expect(mark('Earbuds')).not.toBeChecked()
    expect((await stage()).device).toBeNull()

    for (const name of ['Laptop', 'Phone', 'Car', 'TV bar']) fireEvent.click(mark(name))
    expect(button('Next')).toBeDisabled()
    expect(button('Prev')).toBeDisabled()
    expect(screen.getByText('Pick a device for Prev and Next')).toBeVisible()
  })

  it('goes through the marked devices only, also from an unmarked one', async () => {
    await openEmulation()
    fireEvent.click(row('Mix cube'))
    fireEvent.click(button('Next'))
    await plays('laptop')
    fireEvent.click(button('Next'))
    await plays('phone')
    fireEvent.keyDown(window, { key: 'ArrowRight' })
    await plays('car')
    fireEvent.keyDown(window, { key: 'ArrowLeft' })
    await plays('phone')
    // The arrows of a text field and of a slider stay theirs.
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Note' }), { key: 'ArrowRight' })
    fireEvent.keyDown(screen.getByRole('slider', { name: 'Emulation level' }), { key: 'ArrowLeft' })
    expect((await stage()).device).toEqual(device('phone'))

    fireEvent.click(row('Club PA'))
    fireEvent.click(button('Prev'))
    await plays('tv')
  })

  it('sends the device, mono and the reference level as one', async () => {
    await openEmulation()
    fireEvent.click(row('Car'))
    fireEvent.click(screen.getByRole('switch', { name: 'Mono' }))
    fireEvent.click(screen.getByRole('switch', { name: 'Reference level' }))
    await waitFor(async () =>
      expect(await stage()).toEqual({ mix: 'mono', offsetDb: -10, device: device('car') }),
    )
    expect(status()).toHaveTextContent(/You hear Car on .+, in mono\./)

    fireEvent.click(button('L'))
    await waitFor(async () => expect((await stage()).mix).toBe('left'))
    expect(screen.getByRole('switch', { name: 'Mono' })).not.toBeChecked()
    expect(screen.getByText('Solo is not a balance change.')).toBeVisible()
    expect(status()).toHaveTextContent(/You hear Car on .+, left channel only\./)

    fireEvent.click(button('Lower the reference level'))
    await waitFor(async () => expect((await stage()).offsetDb).toBe(-11))
    fireEvent.click(screen.getByRole('switch', { name: 'Mono' }))
    await waitFor(async () => expect((await stage()).mix).toBe('mono'))
    expect(button('Both')).toHaveAttribute('aria-pressed', 'true')
  })

  it('adds the level to the reference cut, inside the limits of the stage', async () => {
    await openEmulation()
    fireEvent.click(row('Car'))
    const slider = screen.getByRole('slider', { name: 'Emulation level' })
    fireEvent.keyDown(slider, { key: 'End' })
    await waitFor(async () => expect((await stage()).offsetDb).toBe(6))
    fireEvent.click(screen.getByRole('switch', { name: 'Reference level' }))
    await waitFor(async () => expect((await stage()).offsetDb).toBe(-4))

    const cut = screen.getByRole('spinbutton', { name: 'Reference cut in dB' })
    fireEvent.change(cut, { target: { value: '-99' } })
    fireEvent.blur(cut)
    fireEvent.keyDown(slider, { key: 'Home' })
    await waitFor(async () => expect((await stage()).offsetDb).toBe(-40))

    // Another device starts at its level match again.
    fireEvent.click(row('Phone'))
    await waitFor(async () =>
      expect(await stage()).toMatchObject({ offsetDb: -40, device: device('phone') }),
    )
    expect(slider).toHaveAttribute('aria-valuenow', '0')
  })

  it('takes out only the correction with Before, and After brings it back', async () => {
    await openEmulation()
    const before = button('Before')
    await waitFor(() => expect(before).toBeEnabled())
    expect(button('After')).toHaveAttribute('aria-pressed', 'true')
    fireEvent.click(before)
    await waitFor(async () =>
      expect(await api.getCorrection()).toMatchObject({ bypassed: true, eqHeard: true }),
    )
    expect(before).toHaveAttribute('aria-pressed', 'true')
    fireEvent.click(button('After'))
    await waitFor(async () => expect((await api.getCorrection()).bypassed).toBe(false))
  })

  it('shows Before for the B key and for a bypass set elsewhere', async () => {
    await openEmulation()
    const before = button('Before')
    await waitFor(() => expect(before).toBeEnabled())
    fireEvent.keyDown(window, { key: 'b' })
    expect(before).toHaveAttribute('aria-pressed', 'true')
    fireEvent.keyUp(window, { key: 'b' })
    expect(button('After')).toHaveAttribute('aria-pressed', 'true')

    // The tray bypasses everything, the EQ too.
    await act(async () => emitMockCorrection(await api.correctionSetBypass(true, false)))
    await waitFor(() => expect(before).toHaveAttribute('aria-pressed', 'true'))
    expect(status()).toHaveTextContent('Bypass is on, so the emulation is not heard.')
    fireEvent.click(button('End bypass'))
    await waitFor(() => expect(button('After')).toHaveAttribute('aria-pressed', 'true'))
  })

  it('leaves a bypass of the whole sound on when the tab opens and closes', async () => {
    render(<App />)
    fireEvent.pointerDown(await screen.findByTestId('bypass-button'))
    await waitFor(async () => expect((await api.getCorrection()).bypassed).toBe(true))
    // Held long enough to stay on.
    await new Promise((resolve) => setTimeout(resolve, 700))
    fireEvent.pointerUp(screen.getByTestId('bypass-button'))
    fireEvent.click(screen.getByRole('tab', { name: 'Emulation' }))
    await waitFor(() =>
      expect(status()).toHaveTextContent('Bypass is on, so the emulation is not heard.'),
    )
    leave()
    await waitFor(() => expect(screen.queryByTestId('emulation-status')).toBeNull())
    expect(await api.getCorrection()).toMatchObject({ bypassed: true, eqHeard: false })
  })

  it('ends the emulation and Before when the tab is left', async () => {
    await openEmulation()
    fireEvent.click(row('Car'))
    await waitFor(() => expect(button('Before')).toBeEnabled())
    fireEvent.click(button('Before'))
    await waitFor(async () => expect((await api.getCorrection()).bypassed).toBe(true))
    leave()
    await waitFor(async () => expect((await api.emulationGet()).active).toBe(false))
    await waitFor(async () => expect((await api.getCorrection()).bypassed).toBe(false))
    expect(screen.queryByTestId('emulation-badge')).toBeNull()

    // Away from the tab a bypass takes out the EQ as well.
    fireEvent.pointerDown(await screen.findByTestId('bypass-button'))
    await waitFor(async () =>
      expect(await api.getCorrection()).toMatchObject({ bypassed: true, eqHeard: false }),
    )
  })

  it('goes back to your sound when the emulation ends elsewhere, and offers Start', async () => {
    await openEmulation()
    fireEvent.click(row('Car'))
    fireEvent.click(screen.getByRole('switch', { name: 'Mono' }))
    fireEvent.click(screen.getByRole('switch', { name: 'Reference level' }))
    await waitFor(async () => expect((await stage()).mix).toBe('mono'))

    await act(() => api.stopAudio())
    await waitFor(() =>
      expect(status()).toHaveTextContent(
        'System audio is not running, so the emulation is not heard.',
      ),
    )
    expect(row('Your sound')).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByRole('switch', { name: 'Mono' })).not.toBeChecked()
    expect(screen.getByRole('switch', { name: 'Reference level' })).not.toBeChecked()
    expect(row('Car')).toBeDisabled()
    expect(button('Next')).toBeDisabled()
    expect(screen.getByRole('textbox', { name: 'Note' })).toBeEnabled()
    expect(button('Build report')).toBeEnabled()

    fireEvent.click(button('Start'))
    await waitFor(() => expect(row('Car')).toBeEnabled())
    expect((await stage()).device).toBeNull()
  })

  it('plays a chosen filter file and keeps it when another is refused', async () => {
    await openEmulation()
    fireEvent.change(filterFile(), { target: { files: [goodFile()] } })
    await waitFor(async () =>
      expect((await stage()).device).toMatchObject({ kind: 'file', name: 'speaker.txt' }),
    )
    expect(row('speaker.txt')).toHaveAttribute('aria-pressed', 'true')
    expect(button('Choose another')).toBeEnabled()
    expect(screen.getByTestId('emulation-badge')).toHaveTextContent('Emulation · speaker.txt')
    expect(mark('Your file')).toBeEnabled()

    const bad = new File(['Filter 1: ON PK Fc 1000 Hz Gain 3 dB Q 1\nPreamp: -99 dB\n'], 'bad.txt')
    fireEvent.change(filterFile(), { target: { files: [bad] } })
    expect(await screen.findByText(/^Line 2: /)).toBeVisible()
    expect(row('speaker.txt')).toHaveAttribute('aria-pressed', 'true')
    expect((await stage()).device).toMatchObject({ name: 'speaker.txt' })
  })

  it('names the device and its level in the report and leads back to the note', async () => {
    await openEmulation()
    fireEvent.click(row('Car'))
    const note = screen.getByRole('textbox', { name: 'Note' })
    fireEvent.change(note, { target: { value: 'The kick gets lost.' } })
    fireEvent.click(button('Build report'))
    const report = screen.getByLabelText('Report preview')
    expect(report).toHaveTextContent('Device: Car')
    expect(report).toHaveTextContent('Emulation level: 0.0 dB')
    expect(report).toHaveTextContent('The kick gets lost.')
    expect(report).toHaveFocus()
    expect(screen.getByText('Report ready below · nothing uploaded')).toBeVisible()
    expect(screen.getByText('Not uploaded')).toBeVisible()

    fireEvent.click(button('Back to note'))
    expect(screen.getByRole('textbox', { name: 'Note' })).toHaveFocus()
  })

  it('keeps the note on this computer until the field is cleared', async () => {
    await openEmulation()
    const note = () => screen.getByRole('textbox', { name: 'Note' })
    fireEvent.change(note(), { target: { value: 'Warm bass, thin highs' } })
    expect(JSON.parse(localStorage.getItem(EMULATION_NOTE_KEY) ?? '""')).toBe(
      'Warm bass, thin highs',
    )
    leave()
    fireEvent.click(screen.getByRole('tab', { name: 'Emulation' }))
    expect(note()).toHaveValue('Warm bass, thin highs')

    fireEvent.change(note(), { target: { value: '' } })
    leave()
    fireEvent.click(screen.getByRole('tab', { name: 'Emulation' }))
    expect(note()).toHaveValue('')
  })
})
