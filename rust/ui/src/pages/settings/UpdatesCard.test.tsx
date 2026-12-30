import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { getConfig } from '@/lib/configApi'
import { resetMockBackend } from '@/lib/mock'
import { UpdatesCard } from './UpdatesCard'

describe('UpdatesCard', () => {
  beforeEach(() => {
    window.localStorage.clear()
    resetMockBackend()
  })
  afterEach(() => window.history.replaceState(null, '', '/'))

  it('shows the version and checks on request', async () => {
    const user = userEvent.setup()
    render(<UpdatesCard />)
    expect(await screen.findByText('Not checked yet.')).toBeInTheDocument()
    expect(screen.getByText(/^Neutrafi \d+\.\d+\.\d+$/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Check now' }))
    expect(await screen.findByText(/This is the newest version\./)).toBeInTheDocument()
  })

  it('says why a check failed', async () => {
    window.history.replaceState(null, '', '/?mockUpdate=offline')
    const user = userEvent.setup()
    render(<UpdatesCard />)
    await user.click(await screen.findByRole('button', { name: 'Check now' }))
    expect(await screen.findByText(/could not reach GitHub/)).toBeInTheDocument()
  })

  it('offers a newer version', async () => {
    window.history.replaceState(null, '', '/?mockUpdate=available')
    render(<UpdatesCard />)
    expect(await screen.findByText(/Neutrafi 0\.2\.0 is available\./)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Install and restart' })).toBeEnabled()
  })

  it('switches the automatic check off in the config file', async () => {
    const user = userEvent.setup()
    render(<UpdatesCard />)
    const toggle = screen.getByRole('switch', { name: 'Check for updates automatically' })
    await waitFor(() => expect(toggle).toBeChecked())
    await user.click(toggle)
    await waitFor(() => expect(toggle).not.toBeChecked())
    expect((await getConfig()).config.updates.check).toBe(false)
  })
})
