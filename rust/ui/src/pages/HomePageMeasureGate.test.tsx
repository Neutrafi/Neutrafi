import { render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { CorrectionProvider } from '@/hooks/useCorrection'
import * as hostApi from '@/lib/hostApi'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'
import { resetMockBackend } from '@/lib/mock'
import { HomePage } from './HomePage'
import { homeProps } from '@/test/homeProps'

vi.mock('@/lib/hostApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/hostApi')>()),
  hostPermissions: vi.fn(),
}))

const ROOM_KEY = 'neutrafi.survey.rooms.v1'

describe('Home room measurement on a system without it', () => {
  beforeEach(() => {
    resetMockBackend()
    vi.mocked(hostApi.hostPermissions).mockResolvedValue({
      microphone: 'notDetermined',
      systemAudio: 'notDetermined',
      platform: 'linux',
      canOpenSettings: false,
      liveCorrection: false,
      roomMeasurement: false,
    } as unknown as hostApi.HostPermissions)
  })

  it('offers Measure without a measured room and Verify with one, and says why neither works', async () => {
    const home = (
      <AppearanceProvider>
        <CorrectionProvider enabled onEnabledChange={() => {}}>
          <HomePage {...homeProps()} />
        </CorrectionProvider>
      </AppearanceProvider>
    )
    const check = (name: string) =>
      within(screen.getByTestId('home-correction')).getByRole('button', { name })
    window.localStorage.removeItem(ROOM_KEY)
    const view = render(home)
    await waitFor(() => expect(check('Measure')).toBeDisabled())
    expect(screen.getByText(ROOM_MEASUREMENT_UNAVAILABLE)).toBeInTheDocument()
    view.unmount()

    window.localStorage.setItem(
      ROOM_KEY,
      JSON.stringify([{ version: 1, verifiedAt: Date.now(), activePoints: 7, rmsDb: 2 }]),
    )
    render(home)
    await waitFor(() => expect(check('Verify')).toBeDisabled())
    window.localStorage.removeItem(ROOM_KEY)
  })
})
