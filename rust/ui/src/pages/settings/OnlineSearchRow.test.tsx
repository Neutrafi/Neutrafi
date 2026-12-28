import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getConfig, setConfigSection, subscribeConfigChanges } from '@/lib/configApi'
import type { ConfigSnapshot } from '@/lib/configTypes'
import { OnlineSearchRow } from './OnlineSearchRow'

vi.mock('@/lib/configApi', () => ({
  getConfig: vi.fn(),
  setConfigSection: vi.fn(),
  subscribeConfigChanges: vi.fn(async () => () => {}),
}))

function snapshot(onlineSearch: boolean): ConfigSnapshot {
  return { config: { eq: { online_search: onlineSearch } } } as unknown as ConfigSnapshot
}

describe('OnlineSearchRow', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(subscribeConfigChanges).mockResolvedValue(() => {})
  })

  it('has a working switch and explains what turning it on downloads', async () => {
    vi.mocked(getConfig).mockResolvedValue(snapshot(false))
    vi.mocked(setConfigSection).mockResolvedValue(snapshot(true))
    render(<OnlineSearchRow />)
    const toggle = await screen.findByTestId('online-search-switch')
    await waitFor(() => expect(toggle).toBeEnabled())
    expect(
      screen.getByText(/When on, Calibrate and Import EQ can search OPRA by Roon for corrections/),
    ).toBeInTheDocument()
    fireEvent.click(toggle)
    await waitFor(() =>
      expect(setConfigSection).toHaveBeenCalledWith('eq', { online_search: true }),
    )
    await waitFor(() => expect(screen.getByTestId('online-search-switch')).toBeChecked())
  })

  it('follows an edit of config.toml', async () => {
    vi.mocked(getConfig).mockResolvedValue(snapshot(false))
    let notify: ((next: ConfigSnapshot) => void) | null = null
    vi.mocked(subscribeConfigChanges).mockImplementation(async (onChange) => {
      notify = onChange
      return () => {}
    })
    render(<OnlineSearchRow />)
    const toggle = await screen.findByTestId('online-search-switch')
    expect(toggle).not.toBeChecked()
    await waitFor(() => expect(notify).not.toBeNull())
    act(() => notify?.(snapshot(true)))
    expect(toggle).toBeChecked()
    // An outside edit turns the switch back off without a click.
    act(() => notify?.(snapshot(false)))
    expect(toggle).not.toBeChecked()
  })
})
