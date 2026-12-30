import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { mockInvoke, resetMockBackend } from '@/lib/mock'
import { UpdateNotice } from './UpdateNotice'

function preview(scenario: string) {
  window.history.replaceState(null, '', `/?mockUpdate=${scenario}`)
}

describe('UpdateNotice', () => {
  beforeEach(() => resetMockBackend())
  afterEach(() => {
    window.history.replaceState(null, '', '/')
    vi.restoreAllMocks()
  })

  it('says nothing while there is no newer version', async () => {
    render(<UpdateNotice />)
    await mockInvoke('update_check')
    expect(screen.queryByTestId('update-notice')).not.toBeInTheDocument()
  })

  it('offers the notes and the install, and goes away with Later', async () => {
    preview('available')
    const open = vi.spyOn(window, 'open').mockReturnValue(null)
    const user = userEvent.setup()
    render(<UpdateNotice />)
    expect(await screen.findByRole('status')).toHaveTextContent('Neutrafi 0.2.0 is available')
    await user.click(screen.getByRole('button', { name: "What's new" }))
    expect(open.mock.calls[0]?.[0]).toBe('https://github.com/Neutrafi/Neutrafi/releases/tag/v0.2.0')
    expect(screen.getByRole('button', { name: 'Install and restart' })).toBeEnabled()
    await user.click(screen.getByRole('button', { name: 'Later' }))
    await waitFor(() => expect(screen.queryByTestId('update-notice')).not.toBeInTheDocument())
  })

  it('only offers the download to a copy that cannot replace itself', async () => {
    preview('download')
    render(<UpdateNotice />)
    expect(await screen.findByRole('button', { name: 'Download' })).toBeEnabled()
    expect(screen.queryByRole('button', { name: 'Install and restart' })).not.toBeInTheDocument()
  })

  it('shows the progress in place of the buttons', async () => {
    preview('installing')
    render(<UpdateNotice />)
    expect(await screen.findByText('Downloading… 40 %')).toBeInTheDocument()
    expect(screen.getByRole('progressbar', { name: 'Update download' })).toHaveAttribute(
      'aria-valuenow',
      '40',
    )
    expect(screen.queryByRole('button')).not.toBeInTheDocument()
  })

  it('says why an install failed and offers the download', async () => {
    preview('failed')
    const user = userEvent.setup()
    render(<UpdateNotice />)
    await user.click(await screen.findByRole('button', { name: 'Install and restart' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('The download failed.')
    expect(screen.getByRole('button', { name: 'Download' })).toBeEnabled()
  })
})
