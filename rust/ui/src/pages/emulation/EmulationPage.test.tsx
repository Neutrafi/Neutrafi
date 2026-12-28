import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import App from '@/App'
import * as api from '@/lib/api'
import { resetMockBackend } from '@/lib/mock'
import { COMPARE_NOTE_KEY } from './ComparePage'

async function openEmulation(card: 'Open Compare' | 'Open Translation Check') {
  render(<App />)
  fireEvent.click(await screen.findByRole('tab', { name: 'Emulation' }))
  fireEvent.click(await screen.findByRole('button', { name: card }))
}

async function backendEmulation() {
  return (await api.emulationGet()).settings
}

describe('Emulation tab wiring', () => {
  beforeEach(async () => {
    resetMockBackend()
    window.history.replaceState(null, '', '/')
    await api.startAudio()
  })

  it('shows only the note with its Start button, no stage controls, while audio is off', async () => {
    await api.stopAudio()
    await openEmulation('Open Compare')
    // The shared snapshot may be stale until the mount refresh lands.
    await waitFor(() =>
      expect(screen.getByTestId('not-heard-notice')).toHaveTextContent(
        'System audio is not running, so checks are not heard.',
      ),
    )
    expect(screen.queryByRole('switch', { name: 'Mono' })).toBeNull()
    expect(screen.queryByTestId('bypass-button')).toBeNull()

    fireEvent.click(screen.getByRole('button', { name: 'Emulation' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Open Translation Check' }))
    const note = await screen.findByTestId('not-heard-notice')
    expect(screen.queryByRole('button', { name: /^Laptop/ })).toBeNull()
    expect((await backendEmulation()).device).toBeNull()

    fireEvent.click(within(note).getByRole('button', { name: 'Start' }))
    await waitFor(async () => expect((await api.audioStatus()).running).toBe(true))
  })

  it('moves the focus to the heading of the page that opens', async () => {
    await openEmulation('Open Compare')
    expect(await screen.findByRole('heading', { name: 'Compare', level: 1 })).toHaveFocus()
    fireEvent.click(screen.getByRole('button', { name: 'Emulation' }))
    expect(await screen.findByRole('heading', { name: 'Emulation', level: 1 })).toHaveFocus()
  })

  it('Compare drives mono and solo on the stage and the header says so', async () => {
    await openEmulation('Open Compare')
    fireEvent.click(await screen.findByRole('switch', { name: 'Mono' }))
    await waitFor(async () => expect((await backendEmulation()).mix).toBe('mono'))
    expect(await screen.findByTestId('emulation-badge')).toHaveTextContent('Emulation · Mono')

    fireEvent.click(screen.getByRole('button', { name: 'L' }))
    await waitFor(async () => expect((await backendEmulation()).mix).toBe('left'))
    expect(screen.getByRole('switch', { name: 'Mono' })).not.toBeChecked()
    expect(screen.getByTestId('emulation-badge')).toHaveTextContent('Emulation · Solo L')

    fireEvent.click(screen.getByRole('switch', { name: 'Reference level' }))
    await waitFor(async () => expect((await backendEmulation()).offsetDb).toBe(-10))

    // Leaving the screen ends the override.
    fireEvent.click(screen.getByRole('button', { name: 'Emulation' }))
    await waitFor(async () => expect((await api.emulationGet()).active).toBe(false))
    await waitFor(() => expect(screen.queryByTestId('emulation-badge')).toBeNull())
  })

  it('Compare A/B takes out the correction and leaves the EQ on', async () => {
    await openEmulation('Open Compare')
    const bypass = await screen.findByTestId('bypass-button')
    fireEvent.pointerDown(bypass)
    await waitFor(async () =>
      expect(await api.getCorrection()).toMatchObject({ bypassed: true, eqHeard: true }),
    )
    fireEvent.pointerUp(bypass)
    await waitFor(async () => expect((await api.getCorrection()).bypassed).toBe(false))

    // Away from the screen a bypass takes out the EQ as well.
    fireEvent.click(screen.getByRole('tab', { name: 'Home' }))
    fireEvent.pointerDown(await screen.findByTestId('bypass-button'))
    await waitFor(async () =>
      expect(await api.getCorrection()).toMatchObject({ bypassed: true, eqHeard: false }),
    )
  })

  it('leaving Compare ends a bypass held there', async () => {
    await openEmulation('Open Compare')
    await screen.findByTestId('bypass-button')
    fireEvent.keyDown(window, { key: 'b' })
    await waitFor(async () => expect((await api.getCorrection()).bypassed).toBe(true))
    fireEvent.click(screen.getByRole('button', { name: 'Emulation' }))
    await waitFor(async () => expect((await api.getCorrection()).bypassed).toBe(false))
  })

  it('keeps the Compare note locally and can clear it', async () => {
    localStorage.removeItem(COMPARE_NOTE_KEY)
    await openEmulation('Open Compare')
    const note = await screen.findByLabelText('Emulation note')
    fireEvent.change(note, { target: { value: 'Warm bass, thin highs' } })
    expect(JSON.parse(localStorage.getItem(COMPARE_NOTE_KEY) ?? '""')).toBe('Warm bass, thin highs')
    fireEvent.click(screen.getByRole('button', { name: 'Emulation' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Open Compare' }))
    expect(screen.getByLabelText('Emulation note')).toHaveValue('Warm bass, thin highs')

    fireEvent.change(screen.getByLabelText('Emulation note'), { target: { value: '' } })
    fireEvent.click(screen.getByRole('button', { name: 'Emulation' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Open Compare' }))
    expect(screen.getByLabelText('Emulation note')).toHaveValue('')
  })

  it('Translation plays the active device, cycles, and clears on exit', async () => {
    await openEmulation('Open Translation Check')
    await waitFor(async () =>
      expect((await backendEmulation()).device).toEqual({ kind: 'builtIn', id: 'laptop' }),
    )
    fireEvent.click(await screen.findByRole('button', { name: /^Phone/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Next' }))
    await waitFor(async () =>
      expect((await backendEmulation()).device).toEqual({ kind: 'builtIn', id: 'phone' }),
    )
    expect(await screen.findByTestId('emulation-badge')).toHaveTextContent('Emulation · Phone')

    fireEvent.click(screen.getByRole('button', { name: 'Exit' }))
    await waitFor(async () => expect((await api.emulationGet()).active).toBe(false))
  })

  it('plays a chosen filter file and drops one the importer rejects', async () => {
    await openEmulation('Open Translation Check')
    const input = await screen.findByTestId('translation-file')
    const good = new File(['Filter 1: ON PK Fc 1000 Hz Gain 3 dB Q 1\n'], 'speaker.txt')
    fireEvent.change(input, { target: { files: [good] } })
    await waitFor(async () =>
      expect((await backendEmulation()).device).toMatchObject({ kind: 'file', name: 'speaker.txt' }),
    )
    expect(screen.getByTestId('emulation-badge')).toHaveTextContent('Emulation · speaker.txt')

    const bad = new File(['not a filter list\n'], 'bad.txt')
    fireEvent.change(input, { target: { files: [bad] } })
    expect(await screen.findByText(/Equalizer APO commands/)).toBeInTheDocument()
    await waitFor(() => expect(screen.getByText('No file chosen')).toBeInTheDocument())
  })
})
