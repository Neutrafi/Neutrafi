import type { Change, Control, MixerState, MixerUnit, Support } from '../mixerApi'
import { applyChange, changeKey } from '../mixerModel'
import { outputsScenario } from './outputsState'

/** The preview's interface: `?outputs=mixer` connects an iD14 MkII. */
const UNIT: MixerUnit = { id: '2708:0008', name: 'Audient iD14 MkII' }

const SOURCES = [
  'Mic 1',
  'Mic 2',
  'Optical 1-2',
  'Optical 3-4',
  'Optical 5-6',
  'Optical 7-8',
  'Computer 1-2',
  'Computer 3-4',
  'Computer 5-6',
]

function switchControl(
  id: string,
  name: string,
  on: boolean,
  support: Support = 'reported',
  source: number | null = null,
): Control {
  return { id, name, source, support, kind: 'switch', on }
}

function initial(): MixerState {
  return {
    ...UNIT,
    mixes: [
      { name: 'Speakers mix', levelDb: 0 },
      { name: 'Cue A', levelDb: -128 },
      { name: 'Cue B', levelDb: -128 },
    ],
    sources: SOURCES.map((name, index) => ({
      name,
      stereo: index > 1,
      cells: [0, 1, 2].map(() => ({ levelDb: null, pan: null, muted: null, soloed: null })),
    })),
    controls: [
      switchControl('mute', 'Mute', false),
      switchControl('dim', 'Dim', false),
      switchControl('mono', 'Mono', false),
      switchControl('polarity', 'Polarity', false),
      switchControl('alt', 'Alt', false),
      switchControl('talkback', 'Talkback', false),
      {
        id: 'dimLevel',
        name: 'Dim level',
        source: null,
        support: 'reported',
        kind: 'level',
        db: -15,
        min: -128,
        max: 0,
      },
      switchControl('headphonesMute', 'Headphones mute', false),
      {
        id: 'headphonesSource',
        name: 'Headphones play',
        source: null,
        support: 'reported',
        kind: 'choice',
        option: 0,
        options: ['Speakers mix', 'Cue A', 'Cue B', 'Computer 3-4', 'Computer 5-6'],
      },
      switchControl('boost1', '+10 dB', false, 'notTested', 0),
      switchControl('phase1', 'Phase', false, 'notTested', 0),
      switchControl('boost2', '+10 dB', false, 'notTested', 1),
      switchControl('phase2', 'Phase', false, 'notTested', 1),
    ],
    outputs: [
      { id: 'out-id14-speakers', support: 'tested' },
      { id: 'out-id14-phones', support: 'tested' },
    ],
    stripSupport: 'reported',
    mixLevelSupport: 'reported',
    notice: null,
    canRestore: false,
  }
}

let mixer = initial()
let saved: Change[] = []

export function resetMixerMock(): void {
  mixer = initial()
  saved = []
}

function apply(change: Change): MixerState {
  mixer = applyChange(mixer, change)
  if (!(change.type === 'switch' && change.control === 'talkback')) {
    saved = [...saved.filter((old) => changeKey(old) !== changeKey(change)), change]
    mixer = { ...mixer, canRestore: true }
  }
  return structuredClone(mixer)
}

export const mixerCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  mixer_list: () => (outputsScenario() === 'mixer' ? [UNIT] : []),
  mixer_state: () => structuredClone(mixer),
  mixer_apply: (args) => apply(args.change as Change),
  mixer_restore: () => {
    for (const change of saved) mixer = applyChange(mixer, change)
    return structuredClone(mixer)
  },
}
