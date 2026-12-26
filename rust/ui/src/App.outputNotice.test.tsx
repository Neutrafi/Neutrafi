import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import App from './App'
import { resetMockBackend, resetOutputsMock } from '@/lib/mock'
import * as outputsApi from '@/lib/outputsApi'

const captured = vi.hoisted(() => ({
  handlers: [] as Array<(message: string) => void>,
}))
const notify = (message: string) => captured.handlers.forEach((handler) => handler(message))

vi.mock('@/lib/outputsApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/outputsApi')>()
  return {
    ...actual,
    subscribeOutputNotices: vi.fn(async (onNotice: (message: string) => void) => {
      captured.handlers.push(onNotice)
      return () => {}
    }),
  }
})

describe('output notices', () => {
  beforeEach(() => {
    resetMockBackend()
    resetOutputsMock()
    captured.handlers = []
    vi.clearAllMocks()
  })

  it('shows an output notice once on every page through the shell notice', async () => {
    render(<App />)
    await screen.findByRole('heading', { name: 'Home' })
    await waitFor(() => expect(captured.handlers).toHaveLength(2))
    await waitFor(() => expect(screen.getByTestId('toast')).toHaveTextContent('Preview mode'))
    act(() => notify('Desk Speakers disconnected. Playing through Built-in Speakers.'))
    expect(screen.getByTestId('toast')).toHaveTextContent('Desk Speakers disconnected.')

    fireEvent.click(screen.getByRole('tab', { name: 'Outputs' }))
    await screen.findByRole('heading', { name: 'Outputs' })
    act(() => notify('Desk Speakers is back. Now playing through Desk Speakers.'))
    expect(
      screen.getAllByText('Desk Speakers is back. Now playing through Desk Speakers.'),
    ).toHaveLength(1)
    // The strip and the note about saved files, once each.
    expect(outputsApi.subscribeOutputNotices).toHaveBeenCalledTimes(2)
  })
})
