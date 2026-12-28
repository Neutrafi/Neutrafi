import { MOCK_INPUT_DEVICES, createMockSurveyEngine } from '@/lib/mock'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { useSyncExternalStore } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  createDraft,
  createInitialState,
  STEP_INDEX,
  type ImportedMicInfo,
  type SurveyDraft,
  type SurveyEngine,
  type SurveyState,
} from '@/lib/survey'
import { saveMicLibrary } from '@/lib/micLibrary'
import { MIC_BY_DEVICE_KEY } from '@/lib/deviceHints'
import * as hostApi from '@/lib/hostApi'
import { SetupStep, micRow } from './SetupStep'

const importedMic: ImportedMicInfo = {
  fileName: 'umik-700-1234.txt',
  model: 'UMIK-1',
  serial: '700-1234',
  orientation: 90,
  pointCount: 5,
  minHz: 20,
  maxHz: 20000,
}

function setupState(
  draftPatch: Partial<SurveyDraft> = {},
  setupPatch: Partial<SurveyDraft['setup']> = {},
): SurveyState {
  const base = createInitialState(createDraft())
  return {
    ...base,
    stepIndex: STEP_INDEX.setup,
    draft: {
      ...base.draft,
      ...draftPatch,
      setup: { ...base.draft.setup, ...setupPatch },
    },
  }
}

function renderSetup(state: SurveyState) {
  const importMic = vi.fn(async () => importedMic)
  const engine = createMockSurveyEngine({ providers: { importMic }, persist: false })
  render(<SetupStep state={state} engine={engine} />)
  return { engine, importMic }
}

function LiveSetup({ engine }: { engine: SurveyEngine }) {
  const state = useSyncExternalStore(engine.subscribe, engine.getState)
  return <SetupStep state={state} engine={engine} />
}

function host(platform: string, canOpenSettings = true): hostApi.HostPermissions {
  return {
    microphone: 'denied',
    systemAudio: 'unsupported',
    platform,
    canOpenSettings,
    liveCorrection: true,
    roomMeasurement: true,
    bitPerfect: false,
  }
}

beforeEach(() => {
  saveMicLibrary({ mics: [], defaultId: null })
  window.localStorage.removeItem(MIC_BY_DEVICE_KEY)
})

afterEach(() => {
  vi.restoreAllMocks()
})

describe('Ready when you are', () => {
  it('fills the Microphone, Output, Speakers and Listening area rows', () => {
    renderSetup(setupState({}, { timing: 'acoustic' }))

    expect(screen.getByRole('heading', { level: 1, name: 'Ready when you are' })).toBeVisible()
    expect(screen.getByText('This is what Neutrafi found.')).toBeInTheDocument()

    const mic = screen.getByTestId('setup-row-microphone')
    expect(mic).toHaveTextContent('Microphone')
    expect(mic).toHaveTextContent('UMIK-1')

    const output = screen.getByTestId('setup-row-output')
    expect(output).toHaveTextContent('Output')
    expect(output).toHaveTextContent('Speakers on outputs 1 and 2')

    const speakers = screen.getByTestId('setup-row-speakers')
    expect(speakers).toHaveTextContent('Speakers')
    expect(speakers).toHaveTextContent('Left and right')
    expect(speakers).toHaveTextContent('Each one is measured on its own')

    const area = screen.getByTestId('setup-row-area')
    expect(area).toHaveTextContent('Listening area')
    expect(area).toHaveTextContent('Just my seat')
    expect(area).toHaveTextContent('15 spots')
    expect(area).not.toHaveTextContent('minutes')

    expect(screen.queryByTestId('setup-row-timing')).toBeNull()
    expect(screen.queryByRole('heading', { name: 'What happens next' })).toBeNull()
  })

  it.each([
    ['another area', setupState({ area: 'sofa' })],
    ['another input', setupState({}, { inputUid: 'mock-built-in' })],
    ['the phone', setupState({}, { micSource: 'phone' })],
    ['other outputs', setupState({}, { outputPair: 2 })],
    ['both speakers together', setupState({}, { channelMode: 'both' })],
    ['no microphone list', { ...setupState(), inputs: [] }],
  ])('says This is your setup, not what was found, with %s', (_, state) => {
    renderSetup(state)
    expect(screen.getByText('This is your setup.')).toBeInTheDocument()
    expect(screen.queryByText('This is what Neutrafi found.')).toBeNull()
  })

  it.each([
    [
      'a second input channel can use the loopback cable',
      { timing: 'loopback' as const, inputChannels: 2 },
      'Loopback cable',
      'The loopback cable keeps time with each capture.',
    ],
    [
      'magnitude only is not automatic',
      { timing: 'none' as const },
      'None · magnitude only',
      'No phase alignment or time-of-flight',
    ],
    [
      'a one-channel microphone cannot use the cable',
      { timing: 'loopback' as const, inputChannels: 1 },
      'Automatic (acoustic)',
      'This input has one channel, so it cannot take a loopback cable. The sweep still runs, but arrival times stay empty.',
    ],
    [
      'the phone has its own clicks',
      { micSource: 'phone' as const, timing: 'loopback' as const, inputChannels: 2 },
      'Automatic (acoustic)',
      'A click before and after each sweep keeps the phone in time.',
    ],
  ])('shows a Timing row when %s', (_, patch, value, detail) => {
    renderSetup(setupState({}, patch))
    const timing = screen.getByTestId('setup-row-timing')
    expect(timing).toHaveTextContent(value)
    expect(timing).toHaveTextContent(detail)
  })

  it('keeps the timing reference, including the loopback cable, in Change setup', () => {
    renderSetup(setupState({}, { timing: 'acoustic' }))
    fireEvent.click(screen.getByTestId('setup-change'))
    const group = screen.getByRole('group', { name: 'Timing reference' })
    expect(group).toHaveTextContent('Automatic (acoustic)')
    expect(group).toHaveTextContent('Loopback cable')
    expect(group).toHaveTextContent('None · magnitude only')
  })

  it('focuses the matching field when Change opens for Output and Speakers', async () => {
    renderSetup(setupState())
    fireEvent.click(
      within(screen.getByTestId('setup-row-output')).getByRole('button', { name: 'Change' }),
    )
    await waitFor(() =>
      expect(within(screen.getByRole('dialog')).getByLabelText('Speakers')).toHaveFocus(),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))

    fireEvent.click(
      within(screen.getByTestId('setup-row-speakers')).getByRole('button', { name: 'Change' }),
    )
    await waitFor(() =>
      expect(
        within(screen.getByRole('group', { name: 'Measurement channels' })).getByRole('button', {
          name: 'Left then right',
        }),
      ).toHaveFocus(),
    )
  })

  it('changes the listening area in a dialog with the Area step', async () => {
    const engine = createMockSurveyEngine({ persist: false })
    engine.startSurvey()
    render(<LiveSetup engine={engine} />)
    expect(screen.getByTestId('setup-row-area')).toHaveTextContent('Just my seat')

    fireEvent.click(
      within(screen.getByTestId('setup-row-area')).getByRole('button', { name: 'Change' }),
    )
    const dialog = screen.getByRole('dialog', { name: 'Listening area' })
    expect(within(dialog).getByRole('group', { name: 'Listening area' })).toBeInTheDocument()
    fireEvent.click(within(dialog).getByTestId('survey-area-sofa'))
    await waitFor(() => expect(engine.getState().draft.area).toBe('sofa'))
    expect(screen.getByTestId('setup-row-area')).toHaveTextContent('Whole sofa')
    expect(screen.getByText('This is your setup.')).toBeInTheDocument()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Done' }))
    expect(screen.queryByRole('dialog', { name: 'Listening area' })).toBeNull()
  })

  it('has no microphone access panel once access is granted', async () => {
    vi.spyOn(hostApi, 'hostPermissions').mockResolvedValue(host('macos'))
    renderSetup({ ...setupState(), permission: 'authorized' })

    expect(screen.getByTestId('setup-row-microphone')).toHaveTextContent('UMIK-1')
    expect(screen.queryByTestId('permission-status')).toBeNull()
    expect(screen.queryByText('Neutrafi can use the microphone.')).toBeNull()
    expect(screen.queryByRole('button', { name: 'Allow microphone' })).toBeNull()
    expect(screen.queryByRole('heading', { name: 'Microphone access' })).toBeNull()
    expect(screen.getByRole('button', { name: 'Refresh devices' })).toBeEnabled()
  })

  it('puts denied access on the Microphone row with both ways forward', async () => {
    vi.spyOn(hostApi, 'hostPermissions').mockResolvedValue(host('macos'))
    renderSetup({ ...setupState(), permission: 'denied' })

    const mic = screen.getByTestId('setup-row-microphone')
    expect(mic).toHaveTextContent('Microphone access is denied.')
    expect(within(mic).getByTestId('permission-status')).toHaveTextContent(
      'Microphone access is denied.',
    )
    expect(
      within(mic).getByText(
        'Open System Settings › Privacy & Security › Microphone, enable Neutrafi, then check again.',
      ),
    ).toBeInTheDocument()
    expect(
      await within(mic).findByRole('button', { name: 'Open System Settings' }),
    ).toBeInTheDocument()
    expect(within(mic).getByRole('button', { name: 'Check again' })).toBeEnabled()
    expect(within(mic).queryByRole('button', { name: 'Allow microphone' })).toBeNull()
    expect(screen.getByRole('button', { name: 'Refresh devices' })).toBeEnabled()
  })

  it('offers Allow microphone when access was not asked yet', async () => {
    vi.spyOn(hostApi, 'hostPermissions').mockResolvedValue(host('macos'))
    const { engine } = renderSetup({ ...setupState(), permission: 'notDetermined' })
    const request = vi.spyOn(engine, 'requestPermission').mockResolvedValue()

    const mic = screen.getByTestId('setup-row-microphone')
    expect(mic).toHaveTextContent('Neutrafi needs microphone access to measure.')
    expect(
      await within(mic).findByText(
        'Allow microphone asks macOS for permission now. Without it Neutrafi cannot measure.',
      ),
    ).toBeInTheDocument()
    const allow = within(mic).getByRole('button', { name: 'Allow microphone' })
    expect(allow).toBeEnabled()
    expect(within(mic).queryByRole('button', { name: 'Open System Settings' })).toBeNull()
    fireEvent.click(allow)
    expect(request).toHaveBeenCalled()
    expect(screen.getByRole('button', { name: 'Refresh devices' })).toBeEnabled()
  })

  it('names only the steps Windows has when microphone access is denied', async () => {
    vi.spyOn(hostApi, 'hostPermissions').mockResolvedValue(host('windows'))
    renderSetup({ ...setupState(), permission: 'denied' })

    const mic = screen.getByTestId('setup-row-microphone')
    expect(await within(mic).findByRole('button', { name: 'Open Settings' })).toBeInTheDocument()
    expect(
      within(mic).getByText(
        'Open Settings › Privacy & security › Microphone, let desktop apps access the microphone, then choose Refresh devices.',
      ),
    ).toBeInTheDocument()
    expect(within(mic).queryByRole('button', { name: 'Check again' })).toBeNull()
    expect(within(mic).queryByRole('button', { name: 'Allow microphone' })).toBeNull()
    expect(screen.getByRole('button', { name: 'Refresh devices' })).toBeEnabled()
  })

  it('offers Settings alone on Windows when access was not asked yet', async () => {
    vi.spyOn(hostApi, 'hostPermissions').mockResolvedValue(host('windows'))
    renderSetup({ ...setupState(), permission: 'notDetermined' })

    const mic = screen.getByTestId('setup-row-microphone')
    expect(await within(mic).findByRole('button', { name: 'Open Settings' })).toBeInTheDocument()
    expect(within(mic).getByText(hostApi.WINDOWS_MIC_PRIVACY)).toBeInTheDocument()
    expect(within(mic).queryByRole('button', { name: 'Allow microphone' })).toBeNull()
    expect(within(mic).queryByRole('button', { name: 'Check again' })).toBeNull()
    expect(within(mic).queryByRole('button', { name: 'Open System Settings' })).toBeNull()
  })

  it('names the Linux microphone rule without a permission prompt', async () => {
    vi.spyOn(hostApi, 'hostPermissions').mockResolvedValue(host('linux', false))
    renderSetup({ ...setupState(), permission: 'notDetermined' })

    const mic = screen.getByTestId('setup-row-microphone')
    expect(await within(mic).findByText(hostApi.NO_MIC_PROMPT_LINUX)).toBeInTheDocument()
    expect(within(mic).getByRole('button', { name: 'Allow microphone' })).toBeEnabled()
    expect(within(mic).queryByRole('button', { name: 'Open System Settings' })).toBeNull()
  })

  it('says room measurement is unavailable instead of waiting for microphone access', () => {
    const state = setupState()
    const engine = createMockSurveyEngine({ persist: false })
    render(<SetupStep state={state} engine={engine} measurementAvailable={false} />)
    expect(screen.getByText(/Room measurement is not available on this system/)).toBeInTheDocument()
    expect(screen.queryByTestId('permission-status')).not.toBeInTheDocument()
    expect(screen.queryByTestId('setup-row-microphone')).not.toBeInTheDocument()
    expect(screen.queryByText('Ready when you are')).not.toBeInTheDocument()
  })

  it('shows imported file details in the Change dialog and warns under the row on a mismatch', async () => {
    renderSetup(setupState({ micId: 'imported', importedMic, orientation: 90 }))
    const mic = screen.getByTestId('setup-row-microphone')
    expect(mic).toHaveTextContent('Calibration for serial 700-1234 found')
    expect(screen.queryByTestId('mic-file-details')).not.toBeInTheDocument()

    fireEvent.click(within(mic).getByRole('button', { name: 'Change' }))
    const details = screen.getByTestId('mic-file-details')
    expect(details).toHaveTextContent('UMIK-1')
    expect(details).toHaveTextContent('5 points')
    expect(details).toHaveTextContent('20–20000 Hz')
    expect(details).toHaveTextContent('File says 90°')
    expect(screen.getByRole('group', { name: 'Microphone orientation' })).toBeInTheDocument()
    cleanup()

    renderSetup(setupState({ micId: 'imported', importedMic, orientation: 0 }))
    const mismatch = screen.getByTestId('setup-row-microphone')
    expect(within(mismatch).getByTestId('mic-file-details')).toHaveTextContent(
      'This file says 90°, you chose 0°.',
    )
  })

  it('offers Add file and a quiet uncalibrated opt-out for a mic without a file', () => {
    const volt = { input: 'Volt 2', inputUid: 'mock-volt-2', inputChannels: 2 }
    const { engine } = renderSetup(setupState({}, volt))

    const mic = screen.getByTestId('setup-row-microphone')
    expect(mic).toHaveTextContent('Volt 2')
    expect(mic).toHaveTextContent('Unknown mic, assumed flat')
    expect(within(mic).getByRole('button', { name: 'Add file' })).toBeEnabled()
    expect(within(mic).getByRole('button', { name: 'Change' })).toBeEnabled()
    expect(within(mic).getByRole('button', { name: 'Continue uncalibrated' })).toBeEnabled()

    fireEvent.click(within(mic).getByRole('button', { name: 'Continue uncalibrated' }))
    const { flatMicFor } = engine.getState().draft.setup
    cleanup()
    renderSetup(setupState({}, { ...volt, flatMicFor }))
    expect(screen.getByTestId('setup-row-microphone')).toHaveTextContent('Flat mic assumed')
    expect(
      within(screen.getByTestId('setup-row-microphone')).queryByRole('button', {
        name: 'Continue uncalibrated',
      }),
    ).not.toBeInTheDocument()
  })

  it('warns about a built-in mic, also once it is used without a file', () => {
    const builtIn = { input: 'Built-in microphone', inputUid: 'mock-built-in' }
    const inputs = [...MOCK_INPUT_DEVICES]
    renderSetup({ ...setupState({}, builtIn), inputs })
    const mic = () => screen.getByTestId('setup-row-microphone')
    expect(mic()).toHaveTextContent('Not a measurement mic')
    expect(within(mic()).getByRole('button', { name: 'Add file' })).toBeEnabled()

    cleanup()
    renderSetup({ ...setupState({}, { ...builtIn, flatMicFor: 'mock-built-in' }), inputs })
    expect(mic()).toHaveTextContent(
      'Correction covers the bass, 20–350 Hz. You can choose full range later.',
    )
    expect(mic()).not.toHaveTextContent('Flat mic assumed')
    expect(within(mic()).queryByRole('button', { name: 'Continue uncalibrated' })).toBeNull()
  })

  it('shows the uncalibrated phone variant for a phone microphone', () => {
    renderSetup(setupState({}, { micSource: 'phone' }))

    const mic = screen.getByTestId('setup-row-microphone')
    expect(mic).toHaveTextContent('Uncalibrated phone')
    expect(mic).toHaveTextContent(
      'Correction covers the bass, 20–350 Hz. You can choose full range later.',
    )
    expect(within(mic).getByTestId('mic-source-note')).toHaveTextContent('Join survey')
    expect(within(mic).queryByRole('button', { name: 'Add file' })).not.toBeInTheDocument()
  })
})

describe('micRow', () => {
  const base = {
    micSource: 'phone' as const,
    deviceName: null,
    knownMic: null,
    bassOnly: false,
    activeFile: null,
    phoneName: 'iPhone 15 Pro',
  }

  it('asks nothing about a microphone that is not there', () => {
    const row = micRow({ ...base, micSource: 'device', phoneName: null, phoneApproved: false })
    expect(row).toEqual({
      name: 'No input',
      detail: null,
      tone: null,
      body: null,
      offersUpload: false,
    })
  })

  it('does not name the mic of a saved draft once no microphone is found', () => {
    const state = setupState({}, { input: 'UMIK-1', inputUid: 'gone' })
    renderSetup({ ...state, inputs: [], devicesError: 'No microphone found.' })
    const mic = screen.getByTestId('setup-row-microphone')
    expect(mic).toHaveTextContent('No input')
    expect(mic).not.toHaveTextContent('Unknown mic')
    expect(within(mic).queryByRole('button', { name: 'Add file' })).toBeNull()
  })

  it('reads an approved phone model as compensated', () => {
    const row = micRow({ ...base, phoneApproved: true })
    expect(row.name).toBe('iPhone 15 Pro')
    expect(row.detail).toBe('Approved model · built-in compensation')
    expect(row.tone).toBe('live')
    expect(row.body).toBe('Neutrafi has measured this phone model and corrects for it.')
    expect(row.offersUpload).toBe(false)
  })

  it('reads a phone without a compensation entry as uncalibrated', () => {
    const row = micRow({ ...base, phoneName: 'Pixel 6a', phoneApproved: false })
    expect(row.name).toBe('Pixel 6a')
    expect(row.detail).toBe('Uncalibrated phone')
    expect(row.tone).toBe('warn')
  })

  it('reads an active file without a serial as found', () => {
    const row = micRow({
      micSource: 'device',
      deviceName: 'UMIK-1',
      knownMic: { id: 'umik-1', label: 'miniDSP UMIK-1' },
      bassOnly: false,
      activeFile: { serial: null },
      phoneName: null,
      phoneApproved: false,
    })
    expect(row.detail).toBe('Calibration file found')
    expect(row.tone).toBe('live')
    expect(row.offersUpload).toBe(false)
  })

  it('reads a known mic without a file as needing a file or an opt-out', () => {
    const row = micRow({
      micSource: 'device',
      deviceName: 'UMIK-1',
      knownMic: { id: 'umik-1', label: 'miniDSP UMIK-1' },
      bassOnly: false,
      activeFile: null,
      phoneName: null,
      phoneApproved: false,
    })
    expect(row.detail).toBe('No calibration, assumed flat')
    expect(row.body).toBeNull()
    expect(row.offersUpload).toBe(true)
  })
})
