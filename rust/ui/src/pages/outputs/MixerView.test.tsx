import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import * as mixerApi from '@/lib/mixerApi'
import { resetMixerMock } from '@/lib/mock/mixer'
import { resetOutputsMock } from '@/lib/mock/outputs'
import { OutputsPage } from './OutputsPage'

const openMixer = async () => {
  render(<OutputsPage />)
  fireEvent.click(await screen.findByRole('button', { name: 'Mixer' }))
  await screen.findByRole('group', { name: 'Mic 1' })
}

const fader = (name: string) => screen.getByRole('slider', { name: `${name} level` })

describe('Outputs mixer', () => {
  beforeEach(() => {
    vi.restoreAllMocks()
    window.history.replaceState(null, '', '?outputs=mixer')
    resetOutputsMock()
    resetMixerMock()
  })
  afterEach(() => window.history.replaceState(null, '', '/'))

  it('is offered only while an interface with a mixer is connected', async () => {
    window.history.replaceState(null, '', '/')
    resetOutputsMock()
    render(<OutputsPage />)
    await screen.findByRole('button', { name: 'Scan again' })
    await act(async () => {})
    expect(screen.queryByRole('button', { name: 'Mixer' })).toBeNull()
  })

  it('sends nothing by itself and shows an unreported level as unknown', async () => {
    const apply = vi.spyOn(mixerApi, 'applyMixer')
    const restore = vi.spyOn(mixerApi, 'restoreMixer')
    await openMixer()

    expect(fader('Mic 1 in Speakers mix')).toHaveAttribute('aria-valuetext', 'Unknown')
    expect(screen.getByRole('textbox', { name: 'Mic 1 in Speakers mix level in dB' })).toHaveValue(
      '',
    )
    expect(screen.getByRole('button', { name: /^Mute Mic 1/ })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Restore last mix' })).toBeDisabled()
    expect(apply).not.toHaveBeenCalled()
    expect(restore).not.toHaveBeenCalled()
  })

  it('takes no step from an unknown level, only an exact one', async () => {
    const apply = vi.spyOn(mixerApi, 'applyMixer')
    await openMixer()
    const slider = fader('Mic 1 in Speakers mix')
    for (const key of ['ArrowUp', 'ArrowRight', 'PageUp', 'End', 'ArrowDown']) {
      fireEvent.keyDown(slider, { key })
    }
    await act(async () => {})
    expect(apply).not.toHaveBeenCalled()

    const field = screen.getByRole('textbox', { name: 'Mic 1 in Speakers mix level in dB' })
    fireEvent.change(field, { target: { value: '-12' } })
    fireEvent.keyDown(field, { key: 'Enter' })
    await waitFor(() =>
      expect(apply).toHaveBeenCalledWith('2708:0008', {
        type: 'level',
        source: 0,
        mix: 0,
        db: -12,
      }),
    )
    // Known now, so keys step from it and the strip can be muted.
    fireEvent.keyDown(fader('Mic 1 in Speakers mix'), { key: 'ArrowUp' })
    await waitFor(() =>
      expect(apply).toHaveBeenLastCalledWith('2708:0008', expect.objectContaining({ db: -11 })),
    )
    expect(screen.getByRole('button', { name: /^Mute Mic 1/ })).toBeEnabled()
    expect(screen.getByRole('button', { name: /^Solo Mic 1/ })).toBeDisabled()
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Restore last mix' })).toBeEnabled(),
    )
  })

  it('shows the monitor, what is verified and the source of the headphones', async () => {
    await openMixer()
    const monitor = screen.getByRole('region', { name: 'Monitor' })
    expect(within(monitor).getByText('Audient iD14 (Headphones)')).toBeInTheDocument()
    expect(within(monitor).getAllByText('Tested')).toHaveLength(2)
    expect(within(monitor).getAllByText('Reported').length).toBeGreaterThan(5)
    fireEvent.change(within(monitor).getByRole('combobox', { name: 'Headphones play' }), {
      target: { value: '1' },
    })
    await waitFor(() =>
      expect(within(monitor).getByRole('combobox', { name: 'Headphones play' })).toHaveValue('1'),
    )
    fireEvent.click(within(monitor).getByRole('button', { name: 'Dim' }))
    await waitFor(() =>
      expect(within(monitor).getByRole('button', { name: 'Dim' })).toHaveAttribute(
        'aria-pressed',
        'true',
      ),
    )
  })
})
