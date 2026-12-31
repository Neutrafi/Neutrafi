import type { Change, MixerState, MixerUnit } from '../mixerApi'
import { applyChange, changeKey } from '../mixerModel'
import { largeMixers } from './mixerLarge'
import { choiceControl, levelControl, source, switchControl } from './mixerParts'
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

function id14(): MixerState {
  return {
    ...UNIT,
    mixes: [
      { name: 'Speakers mix', levelDb: null, hasLevel: false },
      { name: 'Cue A', levelDb: -128, hasLevel: true },
      { name: 'Cue B', levelDb: -128, hasLevel: true },
    ],
    sources: SOURCES.map((name, index) => source(name, index > 1, 3)),
    controls: [
      switchControl('mute', 'Mute', false),
      switchControl('dim', 'Dim', false),
      switchControl('mono', 'Mono', false),
      switchControl('polarity', 'Polarity', false),
      switchControl('alt', 'Alt', false),
      switchControl('talkback', 'Talkback', false),
      levelControl('dimLevel', 'Dim level', -15, -128, 0),
      switchControl('headphonesMute', 'Headphones mute', false),
      choiceControl('headphonesSource', 'Headphones play', 0, [
        'Speakers mix',
        'Cue A',
        'Cue B',
        'Computer 3-4',
        'Computer 5-6',
      ]),
      switchControl('boost1', '+10 dB', false, { support: 'notTested', source: 0 }),
      switchControl('phase1', 'Phase', false, { support: 'notTested', source: 0 }),
      switchControl('boost2', '+10 dB', false, { support: 'notTested', source: 1 }),
      switchControl('phase2', 'Phase', false, { support: 'notTested', source: 1 }),
    ],
    outputs: [
      { id: 'out-id14-speakers', support: 'tested' },
      { id: 'out-id14-phones', support: 'tested' },
    ],
    stripSupport: 'reported',
    mixLevelSupport: 'reported',
    notice: null,
    sourceMaxDb: 6,
    mixMaxDb: 0,
    keepsMix: false,
    live: false,
    canRestore: false,
  }
}

const initial = () => new Map([id14(), ...largeMixers()].map((state) => [state.id, state]))

let mixers = initial()
let saved: Change[] = []

export function resetMixerMock(): void {
  mixers = initial()
  saved = []
}

function listed(): MixerUnit[] {
  const scenario = outputsScenario()
  if (scenario === 'mixer') return [UNIT]
  if (scenario !== 'mixer-large') return []
  return largeMixers().map(({ id, name }) => ({ id, name }))
}

function apply(id: string, change: Change): MixerState {
  let mixer = applyChange(mixers.get(id)!, change)
  const forgotten = change.type === 'switch' && change.control === 'talkback'
  if (!mixer.keepsMix && !forgotten) {
    saved = [...saved.filter((old) => changeKey(old) !== changeKey(change)), change]
    mixer = { ...mixer, canRestore: true }
  }
  mixers.set(id, mixer)
  return structuredClone(mixer)
}

export const mixerCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  mixer_list: listed,
  mixer_state: (args) => structuredClone(mixers.get(args.id as string)),
  mixer_apply: (args) => apply(args.id as string, args.change as Change),
  mixer_restore: (args) => {
    let mixer = mixers.get(args.id as string)!
    for (const change of saved) mixer = applyChange(mixer, change)
    mixers.set(mixer.id, mixer)
    return structuredClone(mixer)
  },
  // Nothing turns a knob in the preview.
  mixer_wait: () => new Promise((resolve) => setTimeout(() => resolve(false), 3000)),
}
