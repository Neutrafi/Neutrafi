import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ComponentProps } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { CorrectionProvider } from '@/hooks/useCorrection'
import { OutputViewProvider, type OutputView } from '@/hooks/useOutputView'
import { resetMockBackend } from '@/lib/mock'
import { newSound } from '@/lib/outputView'
import { seedProfiles } from '@/lib/profiles'
import { saveRoomProfile, type SavedRoomProfile } from '@/lib/survey'
import { presetById } from '@/lib/target'
import type { Profile } from '@/types'
import { HomePage } from './HomePage'
import { FLAT_SUMMARY, homeProps, ROOM_SUMMARY } from '@/test/homeProps'

const room: SavedRoomProfile = {
  version: 1,
  name: 'Room',
  points: 7,
  activePoints: 7,
  verifiedAt: Date.now(),
  rmsDb: 2,
  rt60S: null,
  safetyGainDb: null,
  stale: false,
}

function showing(id: string, correction: string | null): OutputView {
  const nothing = () => {}
  const shown = {
    id,
    name: id,
    kind: 'device' as const,
    connected: true,
    playing: true,
    sound: { ...newSound(), correction },
  }
  return {
    outputs: [shown],
    shown,
    playing: shown,
    live: true,
    outputMissing: false,
    viewed: null,
    error: null,
    view: nothing,
    listen: () => Promise.resolve(),
    adopt: nothing,
    refresh: nothing,
  }
}

function renderHome(view: OutputView, over: Partial<ComponentProps<typeof HomePage>> = {}) {
  const props = homeProps(over)
  render(
    <AppearanceProvider>
      <CorrectionProvider enabled onEnabledChange={() => {}}>
        <OutputViewProvider value={view}>
          <HomePage {...props} />
        </OutputViewProvider>
      </CorrectionProvider>
    </AppearanceProvider>,
  )
  return props
}

const half = () => screen.getByTestId('home-correction')

describe('the correction on Home', () => {
  beforeEach(() => {
    resetMockBackend()
    window.localStorage.clear()
    saveRoomProfile({ ...room, profileId: 'room-desk', output: 'monitors' })
    // Measured last, and its check failed.
    saveRoomProfile({ ...room, profileId: 'room-tv', output: 'speakers', stale: true })
  })

  it('reports and checks the room of the output on screen', async () => {
    renderHome(showing('monitors', 'room-desk'))
    expect(half()).toHaveTextContent('From target at your seat2.0 dB')
    expect(half()).toHaveTextContent('Verified just now7 spots')
    await userEvent.click(within(half()).getByRole('button', { name: 'Verify' }))
    expect(window.location.search).toBe('?profile=room-desk')
  })

  it('says that the last check did not pass', () => {
    renderHome(showing('speakers', 'room-tv'))
    expect(half()).toHaveTextContent('Last check didn’t pass2.0 dB')
    expect(within(half()).getByRole('button', { name: 'Verify' })).toBeInTheDocument()
  })

  it('does not take the room of another correction for its own', () => {
    renderHome(showing('monitors', 'room-imported'))
    expect(half()).toHaveTextContent('Not measured here')
    expect(within(half()).getByRole('button', { name: 'Measure' })).toBeInTheDocument()
  })

  it('asks for no room measurement while a headphone correction is on screen', () => {
    const profile = {
      ...seedProfiles()[0],
      correction: { mode: 'headphone', source: 'HD 600 ParametricEQ.txt', filters: [] },
    } as unknown as Profile
    renderHome(showing('headphones', profile.id), {
      profile,
      summary: { ...ROOM_SUMMARY, id: profile.id, name: 'HD 600', kind: 'headphone' },
    })
    expect(half()).toHaveTextContent('Headphone fileHD 600 ParametricEQ.txt')
    expect(within(half()).queryByRole('button', { name: /Measure|Verify/ })).toBeNull()
  })

  it('offers both ways to a first correction, and a menu once there is one', async () => {
    const user = userEvent.setup()
    renderHome(showing('headphones', null), { summary: FLAT_SUMMARY, profiles: [FLAT_SUMMARY] })
    expect(half()).toHaveTextContent('None yet')
    await user.click(within(half()).getByRole('button', { name: 'Import…' }))
    expect(window.location.pathname).toBe('/calibrate/headphones')
    window.history.replaceState({}, '', '/')
  })

  it('switches to another correction from the menu', async () => {
    const user = userEvent.setup()
    const onProfileSelect = vi.fn()
    renderHome(showing('headphones', null), { summary: FLAT_SUMMARY, onProfileSelect })
    await user.click(within(half()).getByRole('button', { name: 'Correction: No correction' }))
    expect(screen.getByRole('menuitemradio', { name: 'No correction' })).toBeChecked()
    await user.click(screen.getByRole('menuitemradio', { name: 'Living room' }))
    expect(onProfileSelect).toHaveBeenCalledWith(ROOM_SUMMARY)
  })

  it('opens the target from its name', async () => {
    const { onOpenTarget } = renderHome(showing('headphones', null), {
      summary: FLAT_SUMMARY,
      targetPreset: 'more-bass',
      targetValues: presetById('more-bass').values,
    })
    await userEvent.click(within(half()).getByTitle('Fine tune the target in EQ'))
    expect(onOpenTarget).toHaveBeenCalledTimes(1)
  })
})
