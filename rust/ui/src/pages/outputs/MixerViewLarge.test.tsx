import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import * as mixerApi from '@/lib/mixerApi'
import { mixerCommands, resetMixerMock } from '@/lib/mock/mixer'
import { resetOutputsMock } from '@/lib/mock/outputs'
import { OutputsPage } from './OutputsPage'

const SCARLETT = '1235:8215@1-2'
const UCX = '2a39:3fd9@1-3'

const openMixer = async () => {
  render(<OutputsPage />)
  fireEvent.click(await screen.findByRole('button', { name: 'Mixer' }))
  await screen.findByRole('group', { name: 'Mixer 1' })
}

const openUcx = async () => {
  await openMixer()
  fireEvent.change(screen.getByRole('combobox', { name: 'Interface' }), {
    target: { value: UCX },
  })
  await screen.findByRole('group', { name: 'Mic/Line 1' })
}

const press = (button: HTMLElement, detail = 1) => fireEvent.click(button, { detail })

const phantom = () => screen.getByRole('button', { name: /Input 1-4 48V/ })

const stored = (id: string) => mixerCommands.mixer_state({ id }) as mixerApi.MixerState

describe('Outputs mixer of a large interface', () => {
  beforeEach(() => {
    vi.restoreAllMocks()
    window.history.replaceState(null, '', '?outputs=mixer-large')
    resetOutputsMock()
    resetMixerMock()
    // Nothing changes on the unit unless a test says so.
    vi.spyOn(mixerApi, 'waitMixer').mockReturnValue(new Promise(() => {}))
  })
  afterEach(() => window.history.replaceState(null, '', '/'))

  it('shows only what the interface has, and offers no restore', async () => {
    const apply = vi.spyOn(mixerApi, 'applyMixer')
    await openMixer()
    expect(screen.getByRole('combobox', { name: 'Mix' })).toHaveValue('0')
    expect(screen.getByText('The interface keeps its mix itself.')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Restore last mix' })).toBeNull()
    expect(screen.queryByRole('button', { name: /^(Mute|Solo) Mixer/ })).toBeNull()
    expect(screen.queryByRole('slider', { name: /pan|balance/ })).toBeNull()
    expect(screen.queryByRole('group', { name: 'Mix level' })).toBeNull()
    expect(screen.queryByText(/plays in the middle/)).toBeNull()
    expect(screen.getByRole('combobox', { name: 'Mixer 1 source' })).toHaveValue('1')
    // A source's own list is on its strip, not beside the monitor.
    const monitor = screen.getByRole('region', { name: 'Monitor' })
    expect(within(monitor).queryByRole('combobox', { name: 'Mixer 1 source' })).toBeNull()
    expect(within(monitor).queryByText('Input 1-4 48V')).toBeNull()
    expect(apply).not.toHaveBeenCalled()
  })

  it('turns phantom power on only with a second press that was meant', async () => {
    const apply = vi.spyOn(mixerApi, 'applyMixer')
    await openMixer()
    press(phantom())
    expect(phantom()).toHaveTextContent('Press again')
    expect(phantom()).toHaveAccessibleName('Press again: Input 1-4 48V')
    expect(screen.getByText(/48 V can damage some microphones/)).toBeInTheDocument()
    // The rest of a double click, and a held key, are not a second press.
    press(phantom(), 2)
    expect(fireEvent.keyDown(phantom(), { key: 'Enter', repeat: true })).toBe(false)
    fireEvent.keyDown(phantom(), { key: 'Escape' })
    press(phantom())
    fireEvent.blur(phantom())
    press(phantom())
    await act(async () => {})
    expect(apply).not.toHaveBeenCalled()

    press(phantom())
    await waitFor(() =>
      expect(apply).toHaveBeenCalledWith(SCARLETT, {
        type: 'switch',
        control: 'phantom1',
        on: true,
      }),
    )
    await waitFor(() => expect(phantom()).toHaveAttribute('aria-pressed', 'true'))
    // Off harms nothing: one press.
    press(phantom())
    await waitFor(() =>
      expect(apply).toHaveBeenLastCalledWith(SCARLETT, expect.objectContaining({ on: false })),
    )
  })

  it('stops asking after a while', async () => {
    const apply = vi.spyOn(mixerApi, 'applyMixer')
    await openMixer()
    vi.useFakeTimers()
    press(phantom())
    act(() => vi.advanceTimersByTime(6000))
    expect(phantom()).not.toHaveTextContent('Press again')
    // The next press asks again, it does not switch on.
    press(phantom())
    expect(phantom()).toHaveTextContent('Press again')
    expect(phantom()).toHaveAttribute('aria-pressed', 'false')
    expect(apply).not.toHaveBeenCalled()
    vi.useRealTimers()
  })

  it('reads again when the unit says something changed', async () => {
    const turned = () => {
      const state = stored(SCARLETT)
      const dim = state.controls.find((control) => control.id === 'dim')
      if (dim?.kind === 'switch') dim.on = true
      return state
    }
    let changed = false
    const read = vi
      .spyOn(mixerApi, 'getMixer')
      .mockImplementation(async (id) => (changed ? turned() : stored(id)))
    let hear: (value: boolean) => void = () => {}
    vi.spyOn(mixerApi, 'waitMixer').mockImplementation(
      () => new Promise((resolve) => (hear = resolve)),
    )
    await openMixer()
    const dim = () => screen.getByRole('button', { name: 'Dim' })
    expect(dim()).toHaveAttribute('aria-pressed', 'false')
    const reads = read.mock.calls.length
    // Nothing happened: the state is not asked for again.
    await act(async () => hear(false))
    expect(read.mock.calls.length).toBe(reads)

    changed = true
    await act(async () => hear(true))
    await waitFor(() => expect(dim()).toHaveAttribute('aria-pressed', 'true'))
  })

  it('says why the first read failed and tries again on request', async () => {
    const read = vi.spyOn(mixerApi, 'getMixer').mockRejectedValue(new Error('No answer.'))
    render(<OutputsPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Mixer' }))
    expect(await screen.findByText('No answer.')).toBeInTheDocument()
    expect(screen.queryByText(/Reading the mixer/)).toBeNull()
    // Another interface can still be chosen.
    expect(screen.getByRole('combobox', { name: 'Interface' })).toBeInTheDocument()

    read.mockImplementation(async (id) => stored(id))
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    expect(await screen.findByRole('group', { name: 'Mixer 1' })).toBeInTheDocument()
    expect(screen.queryByText('No answer.')).toBeNull()
  })

  it('does not read again while something is being moved', async () => {
    const read = vi.spyOn(mixerApi, 'getMixer')
    let hear: (value: boolean) => void = () => {}
    vi.spyOn(mixerApi, 'waitMixer').mockImplementation(
      () => new Promise((resolve) => (hear = resolve)),
    )
    let arrive: () => void = () => {}
    vi.spyOn(mixerApi, 'applyMixer').mockImplementation(
      (id) => new Promise((resolve) => (arrive = () => resolve(stored(id)))),
    )
    await openMixer()
    fireEvent.click(screen.getByRole('button', { name: 'Dim' }))
    const reads = read.mock.calls.length
    await act(async () => hear(true))
    // Longer than the view waits between two looks.
    await act(() => new Promise((resolve) => setTimeout(resolve, 500)))
    expect(read.mock.calls.length).toBe(reads)

    await act(async () => arrive())
    // The switch reads once after it arrived, and the change that was heard once.
    await waitFor(() => expect(read.mock.calls.length).toBe(reads + 2))
  })

  it('switches between interfaces and keeps unknown apart', async () => {
    const apply = vi.spyOn(mixerApi, 'applyMixer')
    await openUcx()
    expect(screen.getByRole('slider', { name: 'ADAT 1 in Analog 1/2 level' })).toHaveAttribute(
      'aria-valuetext',
      'Unknown',
    )
    expect(screen.getByRole('slider', { name: 'Mic/Line 1 in Analog 1/2 pan' })).toHaveValue('0')
    // Outputs 1 and 2 have no mix level: their volume is the monitor's.
    expect(screen.queryByRole('group', { name: 'Mix level' })).toBeNull()
    fireEvent.change(screen.getByRole('combobox', { name: 'Mix' }), { target: { value: '1' } })
    expect(screen.getByRole('group', { name: 'Mix level' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Inst/Line 3 Hi-Z, unknown' })).toBeInTheDocument()
    expect(apply).not.toHaveBeenCalled()
  })

  it('draws no fader where the interface has no path', async () => {
    const state = stored(SCARLETT)
    state.sources[1].cells[0].absent = true
    vi.spyOn(mixerApi, 'getMixer').mockResolvedValue(state)
    await openMixer()
    const strip = screen.getByRole('group', { name: 'Mixer 2' })
    expect(within(strip).queryByRole('slider')).toBeNull()
    expect(within(strip).getByText('Mixer 2 has no path into Mix A')).toBeInTheDocument()
    expect(screen.getByText(/A dash means/)).toBeInTheDocument()
  })
})
