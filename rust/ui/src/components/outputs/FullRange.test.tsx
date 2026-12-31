import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { FullRange } from './FullRange'
import { raiseFullRange, type AudioDevice, type OutputsState } from '@/lib/outputsApi'

vi.mock('@/lib/outputsApi', () => ({ raiseFullRange: vi.fn() }))

const held = { id: 'dev-a', name: 'Main Output', volumeHeldDb: 20 } as AudioDevice
const state = { devices: [] } as unknown as OutputsState

describe('FullRange', () => {
  beforeEach(() => {
    vi.mocked(raiseFullRange).mockReset()
  })

  it('is offered only while a second volume holds the output down', () => {
    const view = render(
      <FullRange device={{ ...held, volumeHeldDb: null }} onState={vi.fn()} onNotice={vi.fn()} />,
    )
    expect(screen.queryByRole('button')).toBeNull()
    view.rerender(<FullRange device={held} onState={vi.fn()} onNotice={vi.fn()} />)
    expect(screen.getByRole('button', { name: 'Use the full range of Main Output' })).toBeEnabled()
    expect(raiseFullRange).not.toHaveBeenCalled()
  })

  it('waits while it works, then shows the new outputs and what was gained', async () => {
    let done: (used: { state: OutputsState; gainedDb: number }) => void = () => {}
    vi.mocked(raiseFullRange).mockReturnValue(new Promise((resolve) => (done = resolve)))
    const onState = vi.fn()
    const view = render(<FullRange device={held} onState={onState} onNotice={vi.fn()} />)
    fireEvent.click(screen.getByRole('button'))
    expect(screen.getByRole('button')).toBeDisabled()
    expect(raiseFullRange).toHaveBeenCalledWith('dev-a')

    done({ state, gainedDb: 20 })
    await waitFor(() => expect(onState).toHaveBeenCalledWith(state))
    // The next outputs no longer offer the button; the result stays.
    view.rerender(
      <FullRange device={{ ...held, volumeHeldDb: null }} onState={onState} onNotice={vi.fn()} />,
    )
    expect(screen.queryByRole('button')).toBeNull()
    expect(screen.getByRole('status')).toHaveTextContent(
      'The sound is as loud as before. You can now turn it up by 20 dB more.',
    )
  })

  it('says why when nothing was changed', async () => {
    vi.mocked(raiseFullRange).mockRejectedValue(new Error('No volume followed.'))
    const onNotice = vi.fn()
    render(<FullRange device={held} onState={vi.fn()} onNotice={onNotice} />)
    fireEvent.click(screen.getByRole('button'))
    await waitFor(() => expect(onNotice).toHaveBeenCalledWith('No volume followed.'))
    expect(screen.queryByRole('status')).toBeNull()
    expect(screen.getByRole('button')).toBeEnabled()
  })
})
