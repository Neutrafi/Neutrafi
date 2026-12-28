import { afterTest, micGainKind, micSensitivityDb, seatSplDb } from '@/lib/levelPrompts'
import { bestInput } from '@/lib/deviceHints'
import { loadMicLibrary } from '@/lib/micLibrary'
import { ROOM_MEASUREMENT_UNAVAILABLE, isLiveMeasurementAvailable } from '@/lib/measureApi'
import type { RoomAnalysis } from '@/lib/roomApi'
import { levelCheckNeeded, micFileNeeded } from './surveyMic'
import { SURVEY_STEPS } from './types'
import type {
  CaptureProblem,
  SurveyChannel,
  SurveyDraft,
  SurveyPoint,
  SurveySetup,
  SurveyState,
  TimingReference,
} from './types'
import {
  MAX_SPOTS,
  DEFAULT_ROOM_NAME,
  MIN_POINTS,
  MIN_SPOTS,
  PREVIEW_INPUT_DEVICES,
  clamp,
  createDraft,
  normalizeDraft,
} from './draft'

export function requiredChannels(state: SurveyState): SurveyChannel[] {
  return state.draft.setup.channelMode === 'both' ? ['both'] : ['left', 'right']
}

/**
 * The timing reference the sweeps really use. The loopback cable needs a second
 * input channel of a wired microphone; without one each sweep stands alone.
 */
export function timingInUse(setup: SurveySetup): TimingReference {
  if (setup.micSource === 'phone') return 'acoustic'
  if (setup.timing === 'loopback' && (setup.inputChannels ?? 1) < 2) return 'acoustic'
  return setup.timing
}

/** The measuring microphone's name; empty without one. */
export function micName({ draft, inputs }: Pick<SurveyState, 'draft' | 'inputs'>): string {
  if (draft.importedMic?.model) return draft.importedMic.model
  if (draft.setup.micSource === 'phone') return 'Your phone'
  return inputs.find((device) => device.uid === draft.setup.inputUid)?.name || draft.setup.input
}

/** Human label for a capture channel. */
export function channelLabel(channel: SurveyChannel): string {
  switch (channel) {
    case 'left':
      return 'L'
    case 'right':
      return 'R'
    default:
      return 'Both together'
  }
}

/** Whether one position has accepted one channel. */
export function pointChannelDone(point: SurveyPoint, channel: SurveyChannel): boolean {
  if (point.channels?.[channel] === true) return true
  return channel === 'both' && point.captured
}

/** Whether every required channel is accepted at one position. */
export function pointChannelsComplete(state: SurveyState, point: SurveyPoint): boolean {
  return requiredChannels(state).every((channel) => pointChannelDone(point, channel))
}

/** Why measuring waits for the person after a device was replaced; null when it does not. */
export function replacedDeviceHold(state: SurveyState): string | null {
  if (state.pendingInput) return 'Confirm the new microphone first.'
  if (state.pendingOutput) return 'Confirm the new output first.'
  if (micFileNeeded(state.draft)) return 'Choose the calibration file of the new microphone first.'
  return levelCheckNeeded(state.draft) ? 'Check the level of the new microphone first.' : null
}

/** Channel checklist for one position, in capture order. */
export function pointChannelState(
  state: SurveyState,
  point: SurveyPoint,
): Array<{ channel: SurveyChannel; done: boolean }> {
  return requiredChannels(state).map((channel) => ({
    channel,
    done: pointChannelDone(point, channel),
  }))
}

export function createInitialState(draft: SurveyDraft = createDraft()): SurveyState {
  draft = normalizeDraft(draft)
  return {
    status: 'idle',
    stepIndex: 0,
    busy: null,
    progress: 0,
    level: null,
    levelAccepted: false,
    phone: 'closed',
    phoneCode: '482 917',
    draft,
    analysis: null,
    design: null,
    verification: null,
    verificationOutcome: 'pass',
    savedProfile: null,
    verify: null,
    lastCapture: null,
    error: null,
    // The browser preview starts usable; the desktop shell waits for the real
    // TCC status and Core Audio device list before Setup can continue.
    permission: isLiveMeasurementAvailable() ? 'unknown' : 'authorized',
    permissionBusy: false,
    inputs: isLiveMeasurementAvailable()
      ? []
      : PREVIEW_INPUT_DEVICES.map((device) => ({ ...device })),
    devicesBusy: false,
    devicesError: null,
    levelLive: null,
  }
}

/** True for the simulated demo room, which has no real seat to verify. */
export function isDemoSurvey(state: SurveyState): boolean {
  return state.demo === true || state.draft.name === 'Demo room (simulated)'
}

export function capturedPoints(state: SurveyState): SurveyPoint[] {
  return state.draft.points.filter((point) => point.captured)
}

/** A new room has the name of its output, until the person names it or measures a spot. */
export function roomName(state: SurveyState, output: string | undefined): string {
  const { name, setup } = state.draft
  const named = name !== DEFAULT_ROOM_NAME && name !== setup.output
  const kept = state.verify || state.refine || capturedPoints(state).length > 0
  return output && !named && !kept ? output : name
}

export function activePoints(state: SurveyState): SurveyPoint[] {
  return state.draft.points.filter((point) => point.captured && point.active)
}

export function currentStep(state: SurveyState): (typeof SURVEY_STEPS)[number] {
  return SURVEY_STEPS[clamp(state.stepIndex, 0, SURVEY_STEPS.length - 1)]
}

/** Whether Setup shows what Neutrafi found: the input it picks itself, and nothing changed. */
export function isFoundSetup({ draft, inputs }: Pick<SurveyState, 'draft' | 'inputs'>): boolean {
  const { micSource, inputUid, outputPair, channelMode, timing, flatMicFor } = draft.setup
  // A calibration file is not a change: Neutrafi also loads the mic's saved one by itself.
  const changed =
    draft.area !== 'seat' ||
    Boolean(flatMicFor) ||
    micSource === 'phone' ||
    (outputPair ?? 0) !== 0 ||
    channelMode !== 'stereo' ||
    timing !== 'acoustic'
  return !changed && inputUid !== '' && inputUid === bestInput(inputs)?.uid
}

export function suggestedPoint(state: SurveyState): SurveyPoint | null {
  return state.draft.points.find((point) => !point.captured && !point.skipped) ?? null
}

/** Where the next spot lies, seen from the seat with the speakers in front; empty without one. */
export function nextSpotText(state: SurveyState): string {
  const [seat] = state.draft.points
  const spot = suggestedPoint(state)
  if (!spot) return ''
  if (spot === seat) return 'Sit at your main seat and hold the mic at ear height.'
  // To the nearest 5 cm: nobody places a mic more exactly by eye.
  const across = Math.round((spot.x - seat.x) * 20) * 5
  const back = Math.round((spot.y - seat.y) * 20) * 5
  const parts = [
    across !== 0 && `${Math.abs(across)} cm ${across < 0 ? 'left' : 'right'}`,
    back !== 0 && `${Math.abs(back)} cm ${back < 0 ? 'in front' : 'behind'}`,
  ].filter(Boolean)
  const place = `${parts.join(' and ')}${back > 0 ? '' : ' of'} your seat`
  return `Go to spot ${spot.label}, ${place}, and hold the mic at ear height.`
}

/** Captured spots against the planned layout. */
export function spotProgress(state: SurveyState): {
  captured: number
  planned: number
  percent: number
} {
  const captured = capturedPoints(state).length
  const planned = Math.min(MAX_SPOTS, state.draft.points.length)
  return { captured, planned, percent: clamp((captured / planned) * 100, 0, 100) }
}

/**
 * When the measure step offers to stop. It only decides when Continue is
 * offered; positions never weight or select captures.
 */
export function stopRule(state: SurveyState): {
  captured: number
  /** "Stop here" is allowed. */
  canStop: boolean
  /** The analysis reports that the average has settled. */
  settled: boolean
  /** No more spots are offered. */
  atCap: boolean
} {
  const captured = capturedPoints(state).length
  const room = state.analysis?.room as RoomAnalysis | undefined
  const convergence = state.convergence ?? room?.convergence ?? null
  const canStop = captured >= MIN_SPOTS
  return {
    captured,
    canStop,
    settled: canStop && convergence?.settled === true,
    atCap:
      captured >= MAX_SPOTS ||
      convergence?.atCap === true ||
      (captured > 0 && suggestedPoint(state) === null),
  }
}

export function continueHint(state: SurveyState, measurementAvailable = true): string | null {
  if (state.busy) return 'Working…'
  switch (currentStep(state).id) {
    case 'setup':
      return setupHint(state, measurementAvailable) ?? micHint(state)
    case 'levels': {
      // Continue once a measured level is good or the user chose to keep
      // going/skip. A loud seat (over 85 dB SPL) still needs a comfortable re-test.
      const level = state.level
      const accepted =
        state.levelAccepted === true ||
        (level !== null &&
          afterTest(
            level,
            micGainKind(state.draft, state.inputs),
            seatSplDb(level, micSensitivityDb(state.draft, loadMicLibrary())),
          ) === 'good')
      return accepted ? null : 'Get a good level before continuing.'
    }
    case 'speakers':
      // The step marks the check found or skipped; only a running check waits.
      return state.draft.speakerCheck === 'pending' ? 'Waiting for both speakers.' : null
    case 'area':
      return null
    case 'measure':
      return capturedPoints(state).length >= MIN_SPOTS
        ? null
        : `Measure at least ${MIN_SPOTS} spots.`
    case 'results':
      return state.analysis && activePoints(state).length >= MIN_POINTS
        ? null
        : `Add at least ${MIN_POINTS} active spots to analyse.`
    case 'target':
      return null
    case 'strength':
      if (state.design) return null
      return state.busy === 'design' ? 'Designing the correction…' : 'Design the correction first.'
    case 'listen':
      return null
    case 'apply':
      if (state.accepted) return null
      if (!state.savedProfile) return 'Save the profile first.'
      return state.verification ? null : 'The filter is saved and on. The check is still missing.'
    default:
      return null
  }
}

function setupHint(state: SurveyState, measurementAvailable: boolean): string | null {
  const phone = state.draft.setup.micSource === 'phone'
  if (!measurementAvailable) return ROOM_MEASUREMENT_UNAVAILABLE
  if (!phone) {
    if (state.permissionBusy || state.devicesBusy) return 'Checking the audio devices…'
    if (state.permission !== 'authorized') {
      return 'Allow microphone access before continuing.'
    }
    if (state.devicesError) return state.devicesError
  }
  if (!state.draft.name.trim()) return 'Name the profile before continuing.'
  if (!phone && !state.draft.setup.inputUid) return 'Choose a microphone input.'
  const rate = state.draft.setup.sampleRate
  // The sweep ends at 20 kHz, which has to be below half the rate.
  if (!phone && rate > 0 && rate <= 40_000) {
    return `This microphone runs at ${rate / 1000} kHz. Measuring needs 44.1 kHz or more. Choose another microphone.`
  }
  if (!state.draft.setup.outputUid) return 'Choose a playback output.'
  if ((state.draft.setup.outputChannels ?? 0) < 2)
    return 'Choose an output with at least two channels.'
  if (
    !Number.isInteger(state.draft.setup.outputPair ?? 0) ||
    (state.draft.setup.outputPair ?? 0) < 0 ||
    (state.draft.setup.outputPair ?? 0) % 2 !== 0 ||
    (state.draft.setup.outputPair ?? 0) + 1 >= (state.draft.setup.outputChannels ?? 0)
  )
    return 'Choose a valid output channel pair.'
  return null
}

/** The microphone panel only shows for a mic on this computer. */
function micHint(state: SurveyState): string | null {
  if (state.draft.setup.micSource === 'phone') return null
  return state.draft.micId || state.draft.importedMic ? null : 'Choose a microphone file.'
}

export function canContinue(state: SurveyState): boolean {
  return continueHint(state) === null && state.stepIndex < SURVEY_STEPS.length - 1
}

export function canGoToStep(state: SurveyState, index: number): boolean {
  return index >= 0 && index <= state.stepIndex && index < SURVEY_STEPS.length
}

/** Frequencies used by every mock response chart. */

const REJECTED_TWICE: Record<CaptureProblem, string> = {
  moved: 'You moved again.',
  clipped: 'The mic clipped again. Turn the speakers or the mic gain down.',
  noisy: 'It was too noisy again. Quiet the room or turn the speakers up.',
}

/** What to do after a spot failed twice, on this screen and on the phone. The seat cannot be skipped. */
export function rejectedTwice(
  state: SurveyState,
  retry: NonNullable<SurveyState['retry']>,
): string {
  const canSkip = retry.pointId !== state.draft.points[0]?.id
  return `${REJECTED_TWICE[retry.reason]} Try once more${canSkip ? ', or skip this spot' : ''}.`
}
