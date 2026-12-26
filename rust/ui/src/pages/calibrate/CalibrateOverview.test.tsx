import { render, renderHook, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { ComponentProps } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { clearStorage } from '@/lib/capturePersistence'
import { resetMockBackend, saveMockCapture } from '@/lib/mock'
import { addMic, saveMicLibrary } from '@/lib/micLibrary'
import { MIC_BY_DEVICE_KEY } from '@/lib/deviceHints'
import { SIDE_CHOICE_KEY } from './useCalibrateSide'
import { CalibrateOverview } from './CalibrateOverview'
import * as api from '@/lib/api'
import * as hostApi from '@/lib/hostApi'
import { OutputViewProvider, useOutputView } from '@/hooks/useOutputView'
import { newSound, type OutputEntry } from '@/lib/outputView'
import {
  createDraft,
  saveRefineRecord,
  saveRoomProfile,
  type SavedRoomProfile,
  type SurveyCapture,
} from '@/lib/survey'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'

function Page(props: Partial<ComponentProps<typeof CalibrateOverview>>) {
  return (
    <CalibrateOverview
      headphonesAddress={false}
      onNavigate={vi.fn()}
      onDiscardDraft={async () => undefined}
      onSaveProfile={vi.fn()}
      onActivate={vi.fn()}
      activeProfileId={null}
      {...props}
    />
  )
}

function renderHub() {
  const onNavigate = vi.fn()
  render(<Page onNavigate={onNavigate} />)
  return { onNavigate }
}

beforeEach(() => {
  resetMockBackend()
  saveMicLibrary({ mics: [], defaultId: null })
  window.localStorage.removeItem(MIC_BY_DEVICE_KEY)
  window.localStorage.removeItem('neutrafi.survey.draft.v1')
  window.sessionStorage.removeItem(SIDE_CHOICE_KEY)
})

describe('Calibrate start', () => {
  it('leads with the Speakers side and what to measure with', async () => {
    const user = userEvent.setup()
    const { onNavigate } = renderHub()

    expect(screen.getByRole('heading', { name: /^Calibrate$/ })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Speakers' })).toHaveAttribute('aria-pressed', 'true')
    expect(
      screen.getByText('Measure at your seat, then listen to the difference.'),
    ).toBeInTheDocument()

    const card = screen.getByTestId('hub-room')
    expect(document.querySelectorAll('#hub-room-title')).toHaveLength(1)
    expect(
      screen.getByRole('heading', { name: 'Hear your speakers, not your room' }),
    ).toBeInTheDocument()
    expect(card).toHaveTextContent(
      'You sit down, Neutrafi plays test sounds, and you hold a microphone at a few spots. About 10 minutes.',
    )
    expect(screen.getByText('Measure with')).toBeInTheDocument()
    expect(screen.getByTestId('hub-mic')).toHaveTextContent(
      'A measurement microphoneOptional calibration file',
    )
    expect(screen.getByTestId('hub-phone')).toHaveTextContent(
      'Your phoneAlso shows each step at your seat',
    )
    expect(
      screen.getByText('Your current Correction stays on until you apply a new one.'),
    ).toBeInTheDocument()
    expect(
      screen.getByText(
        'Calibration files are in Neutrafi’s data folder. Recordings are never uploaded.',
      ),
    ).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Calibrate speakers' }))
    expect(onNavigate).toHaveBeenCalledWith('survey')

    await user.click(screen.getByRole('button', { name: 'Try a demo room' }))
    expect(onNavigate).toHaveBeenCalledWith('survey-demo')

    await user.click(screen.getByRole('button', { name: 'Add file' }))
    expect(onNavigate).toHaveBeenCalledWith('microphones')
    await user.click(screen.getByRole('button', { name: 'Import a .wav' }))
    expect(onNavigate).toHaveBeenCalledWith('import-ir')
  })

  it('names the saved default microphone and keeps a button to change it', () => {
    addMic({
      model: 'UMIK-1',
      serial: null,
      orientation: null,
      sensitivityDb: null,
      range: '20 Hz to 20 kHz',
      points: 2,
      fileName: 'umik.txt',
      calibrationText: '20 0\n20000 0',
    })
    renderHub()
    expect(screen.getByTestId('hub-mic')).toHaveTextContent('UMIK-1Default calibration file')
    expect(screen.getByRole('button', { name: 'Change' })).toBeInTheDocument()
  })

  it('on Linux offers room measurement with no unavailable reason', async () => {
    window.history.replaceState({}, '', '/?platform=linux')
    renderHub()
    expect(await screen.findByRole('button', { name: 'Calibrate speakers' })).toBeInTheDocument()
    expect(screen.queryByText(/Room measurement needs macOS/)).not.toBeInTheDocument()
    window.history.replaceState({}, '', '/')
  })

  it('offers the demo room and the imports where rooms cannot be measured', async () => {
    const host = vi.spyOn(hostApi, 'hostPermissions').mockResolvedValue({
      microphone: 'unsupported',
      systemAudio: 'unsupported',
      platform: 'windows',
      canOpenSettings: true,
      liveCorrection: false,
      roomMeasurement: false,
      bitPerfect: false,
    })
    const user = userEvent.setup()
    const { onNavigate } = renderHub()
    await waitFor(() =>
      expect(screen.getByTestId('hub-room')).toHaveTextContent(ROOM_MEASUREMENT_UNAVAILABLE),
    )
    expect(screen.queryByRole('button', { name: 'Calibrate speakers' })).toBeNull()
    expect(screen.getByRole('button', { name: 'Try a demo room' })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'import a headphone profile' }))
    expect(onNavigate).toHaveBeenCalledWith('headphones')
    host.mockRestore()
  })

  it('says that a phone is connected', async () => {
    const status = await api.remoteStatus()
    vi.spyOn(api, 'remoteStatus').mockResolvedValue({ ...status, connectedPhones: 1 })
    renderHub()
    const row = screen.getByTestId('hub-phone')
    await waitFor(() => expect(row).toHaveTextContent('Phone connected'))
    expect(screen.getByRole('button', { name: 'Pair another' })).toBeInTheDocument()
    vi.mocked(api.remoteStatus).mockRestore()
  })

  it('pairs a phone in a dialog, only after the person asks', async () => {
    const user = userEvent.setup()
    renderHub()

    expect(screen.queryByTestId('phone-handoff-sheet')).not.toBeInTheDocument()
    const pair = screen.getByRole('button', { name: 'Pair' })
    await user.click(pair)
    const dialog = await screen.findByRole('dialog', { name: 'Pair a phone' })
    expect(dialog).toHaveTextContent('Open Neutrafi Remote on the phone')
    expect(await screen.findByText(/Expires in/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Done' }))
    expect(screen.queryByTestId('phone-handoff-sheet')).not.toBeInTheDocument()
    expect(pair).toHaveFocus()
  })
})

function saveProfile(patch: Partial<SavedRoomProfile> = {}) {
  saveRoomProfile({
    version: 1,
    name: 'Den',
    points: 7,
    activePoints: 7,
    verifiedAt: Date.now(),
    rmsDb: 1.4,
    rt60S: 0.31,
    safetyGainDb: -4.5,
    stale: false,
    profileId: 'room-den',
    ...patch,
  })
}

/** Keep a survey for Refine, as a finished measurement does. */
function keepSurvey(profileId: string) {
  const draft = createDraft({ id: `survey-${profileId}` })
  saveRefineRecord(profileId, { draft })
  saveMockCapture(draft.id, { handle: `${draft.id}/p0/left` } as SurveyCapture)
}

describe('the Speakers side: with two measured outputs', () => {
  beforeEach(() => window.localStorage.clear())

  it('shows, refines and verifies the room of the output on screen', async () => {
    const user = userEvent.setup()
    const onNavigate = vi.fn()
    // The TV room was saved last; the window shows the monitors.
    saveProfile({ name: 'Desk', profileId: 'room-desk', output: 'monitors' })
    saveProfile({ name: 'TV room', profileId: 'room-tv', output: 'speakers' })
    for (const id of ['room-desk', 'room-tv']) keepSurvey(id)
    const monitors: OutputEntry = {
      id: 'monitors',
      name: 'Monitors',
      kind: 'device',
      connected: true,
      playing: false,
      sound: { ...newSound(), correction: 'room-desk' },
    }
    const view = { ...renderHook(() => useOutputView()).result.current, shown: monitors }
    render(
      <OutputViewProvider value={view}>
        <Page onNavigate={onNavigate} />
      </OutputViewProvider>,
    )

    expect(screen.getByTestId('hub-room')).toHaveTextContent('Desk')
    await user.click(screen.getByTestId('hub-refine'))
    expect(onNavigate).toHaveBeenLastCalledWith('survey-refine', 'room-desk')
    await user.click(screen.getByRole('button', { name: 'Re-verify' }))
    expect(onNavigate).toHaveBeenLastCalledWith('verify', 'room-desk')
  })
})

describe('the Speakers side: Refine', () => {
  beforeEach(() => window.localStorage.clear())

  it('shows Refine on the room profile that kept its survey', async () => {
    const user = userEvent.setup()
    const onNavigate = vi.fn()
    saveProfile()
    keepSurvey('room-den')
    render(<Page onNavigate={onNavigate} />)

    await user.click(screen.getByTestId('hub-refine'))
    expect(onNavigate).toHaveBeenCalledWith('survey-refine', 'room-den')
  })

  it('says why a room cannot be refined once its recordings are deleted', async () => {
    saveProfile()
    keepSurvey('room-den')
    await clearStorage()
    render(<Page />)

    await waitFor(() => expect(screen.getByTestId('hub-refine')).toBeDisabled())
    expect(screen.getByTestId('hub-refine')).toHaveAccessibleDescription(
      'The recordings of this measurement were deleted, so it cannot be refined. Measure the room again.',
    )
  })

  it('has no Refine when the profile kept no survey', () => {
    saveProfile()
    render(<Page />)
    expect(screen.queryByTestId('hub-refine')).toBeNull()
  })
})

describe('the Speakers side: Re-verify', () => {
  beforeEach(() => window.localStorage.clear())

  it('disables Re-verify with the reason and New measurement without a kept survey', async () => {
    const user = userEvent.setup()
    const onNavigate = vi.fn()
    saveProfile()
    render(<Page onNavigate={onNavigate} />)

    expect(screen.getByRole('button', { name: 'Re-verify' })).toBeDisabled()
    expect(screen.getByTestId('hub-reverify-reason')).toHaveTextContent(
      'This saved room has no measurement to check. Measure the room again.',
    )
    await user.click(screen.getByRole('button', { name: 'New measurement' }))
    expect(onNavigate).toHaveBeenCalledWith('survey')
  })

  it('disables Re-verify for the demo room, which has no seat', () => {
    saveProfile()
    saveRoomProfile({
      version: 1,
      name: 'Demo room (simulated)',
      points: 7,
      activePoints: 7,
      verifiedAt: Date.now(),
      rmsDb: 1.4,
      rt60S: 0.31,
      safetyGainDb: -4.5,
      stale: false,
      profileId: 'room-den',
    })
    saveRefineRecord('room-den', { draft: createDraft() })
    render(<Page />)

    expect(screen.getByRole('button', { name: 'Re-verify' })).toBeDisabled()
    expect(screen.getByTestId('hub-reverify-reason')).toHaveTextContent('demo room has no seat')
    expect(
      screen.getByText('This is the demo room. Measure your own room next.'),
    ).toBeInTheDocument()
  })

  it('opens Verify when the room kept its survey', async () => {
    const user = userEvent.setup()
    const onNavigate = vi.fn()
    saveProfile()
    saveRefineRecord('room-den', { draft: createDraft() })
    render(<Page onNavigate={onNavigate} />)

    await user.click(screen.getByRole('button', { name: 'Re-verify' }))
    expect(onNavigate).toHaveBeenCalledWith('verify', 'room-den')
  })

  it('disables Re-verify when the saved design input is gone', async () => {
    const check = vi.spyOn(api, 'roomHasDesignInput').mockResolvedValue(false)
    saveProfile()
    saveRefineRecord('room-den', { draft: createDraft() })
    render(<Page />)

    await waitFor(() =>
      expect(screen.getByTestId('hub-reverify-reason')).toHaveTextContent(
        'This saved room has no stored design input to check. Measure the room again.',
      ),
    )
    expect(screen.getByRole('button', { name: 'Re-verify' })).toBeDisabled()
    check.mockRestore()
  })

  it('disables Re-verify when room measurement is unavailable here', async () => {
    const host = vi.spyOn(hostApi, 'hostPermissions').mockResolvedValue({
      microphone: 'unsupported',
      systemAudio: 'unsupported',
      platform: 'windows',
      canOpenSettings: true,
      liveCorrection: false,
      roomMeasurement: false,
      bitPerfect: false,
    })
    saveProfile()
    saveRefineRecord('room-den', { draft: createDraft() })
    render(<Page />)

    await waitFor(() =>
      expect(screen.getByTestId('hub-reverify-reason')).toHaveTextContent(
        ROOM_MEASUREMENT_UNAVAILABLE,
      ),
    )
    expect(screen.getByRole('button', { name: 'Re-verify' })).toBeDisabled()
    host.mockRestore()
  })

  it('shows a missing measured value as missing instead of a number', () => {
    saveRoomProfile({
      version: 1,
      name: 'Den',
      points: 7,
      activePoints: 7,
      verifiedAt: Date.now(),
      rmsDb: null,
      rt60S: null,
      safetyGainDb: null,
      stale: false,
      profileId: 'room-den',
    })
    render(<Page />)
    const card = screen.getByTestId('hub-room')
    expect(card).toHaveTextContent('RMS error')
    expect(card).not.toHaveTextContent('1.4 dB')
    expect(screen.getAllByText('—').length).toBeGreaterThan(0)
    expect(screen.queryByText('Verified')).toBeNull()
    expect(card).toHaveTextContent('Not verified')
    expect(screen.getByText(/not checked at your seat yet/)).toBeInTheDocument()
    expect(screen.getByText(/^Measured .* · 7 spots$/)).toBeInTheDocument()
  })
})
