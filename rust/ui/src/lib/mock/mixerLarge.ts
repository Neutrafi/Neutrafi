import type { Control, MixerState, MixSource } from '../mixerApi'
import { choiceControl, levelControl, source, switchControl } from './mixerParts'

const count = (length: number) => Array.from({ length }, (_, index) => index + 1)

/** A source as these two report it: no mute and no solo. */
function strip(
  name: string,
  stereo: boolean,
  pan: boolean,
  levels: Array<number | null>,
): MixSource {
  return {
    ...source(name, stereo, 0),
    pan,
    mute: false,
    solo: false,
    cells: levels.map((levelDb) => ({
      levelDb,
      pan: pan && levelDb !== null ? 0.5 : null,
      muted: null,
      soloed: null,
      absent: false,
    })),
  }
}

/** As the Linux kernel shows a Scarlett 18i20 of the third generation. */
function scarlett(): MixerState {
  const mixes = [...'ABCDEFGHIJ'].map((letter) => `Mix ${letter}`)
  const feeds = [
    'Off',
    ...count(8).map((n) => `Analogue ${n}`),
    ...count(10).map((n) => `PCM ${n}`),
  ]
  const inputs = { group: 'Inputs' }
  const controls: Control[] = [
    ...count(18).map((n) =>
      choiceControl(`feed${n}`, `Mixer ${n} source`, n, feeds, { source: n - 1 }),
    ),
    switchControl('mute', 'Mute', false),
    switchControl('dim', 'Dim', false),
    choiceControl('speakers', 'Speaker Switching', 0, ['Off', 'Main', 'Alt']),
    choiceControl('talkback', 'Talkback', 1, ['Disabled', 'Off', 'On']),
    ...count(2).flatMap((n) => [
      choiceControl(`level${n}`, `Input ${n} level`, 0, ['Line', 'Inst'], inputs),
      switchControl(`pad${n}`, `Input ${n} Pad`, false, inputs),
    ]),
    ...count(8).map((n) => switchControl(`air${n}`, `Input ${n} Air`, false, inputs)),
    switchControl('phantom1', 'Input 1-4 48V', false, { ...inputs, confirm: true }),
    switchControl('phantom5', 'Input 5-8 48V', false, { ...inputs, confirm: true }),
    ...count(10).map((n) =>
      choiceControl(`output${n}`, `Analogue Output ${String(n).padStart(2, '0')}`, n, feeds, {
        group: 'Routing',
      }),
    ),
    ...count(8).map((n) =>
      levelControl(`line${n + 2}`, `Line ${String(n + 2).padStart(2, '0')}`, -12, -127, 0, {
        group: 'Outputs',
      }),
    ),
    ...mixes.map((mix, index) =>
      switchControl(`talkback${index}`, `Talkback Mix ${mix.slice(-1)}`, false, {
        group: 'Talkback',
      }),
    ),
  ]
  return {
    id: '1235:8215@1-2',
    name: 'Focusrite Scarlett 18i20 USB',
    mixes: mixes.map((name) => ({ name, levelDb: null, hasLevel: false })),
    sources: count(18).map((n) =>
      strip(
        `Mixer ${n}`,
        false,
        false,
        mixes.map((_, mix) => (n === mix + 1 ? 0 : -128)),
      ),
    ),
    controls,
    outputs: [{ id: 'out-scarlett', support: 'reported' }],
    stripSupport: 'notTested',
    mixLevelSupport: 'notTested',
    notice: null,
    sourceMaxDb: 12,
    mixMaxDb: 0,
    keepsMix: true,
    live: true,
    canRestore: false,
  }
}

/** A Fireface UCX II in class-compliant mode that has sent part of its mix. */
function ucx2(): MixerState {
  const pairs = [
    'Analog 1/2',
    'Analog 3/4',
    'Analog 5/6',
    'Phones 7/8',
    'SPDIF',
    'AES',
    'ADAT 1/2',
    'ADAT 3/4',
    'ADAT 5/6',
    'ADAT 7/8',
  ]
  const inputs = [
    'Mic/Line 1',
    'Mic/Line 2',
    'Inst/Line 3',
    'Inst/Line 4',
    ...count(4).map((n) => `Analog ${n + 4}`),
    'SPDIF L',
    'SPDIF R',
    'AES L',
    'AES R',
    ...count(8).map((n) => `ADAT ${n}`),
  ]
  const group = { group: 'Inputs' }
  return {
    id: '2a39:3fd9@1-3',
    name: 'RME Fireface UCX II',
    mixes: pairs.map((name, mix) => ({ name, levelDb: mix ? 0 : null, hasLevel: mix > 0 })),
    sources: [
      ...inputs.map((name, index) =>
        strip(
          name,
          false,
          true,
          pairs.map(() => (index < 2 ? -12 : index < 8 ? -128 : null)),
        ),
      ),
      ...pairs.map((_, pair) =>
        strip(
          `Playback ${pair * 2 + 1}/${pair * 2 + 2}`,
          true,
          true,
          pairs.map((_, mix) => (mix === pair ? 0 : -128)),
        ),
      ),
    ],
    controls: [
      switchControl('dim', 'Dim', false),
      switchControl('mono', 'Mono', false),
      levelControl('dimLevel', 'Dim level', -20, -65, 0),
      ...count(2).flatMap((n) => [
        switchControl(`phantom${n - 1}`, `Mic/Line ${n} 48V`, false, { ...group, confirm: true }),
        levelControl(`gain${n - 1}`, `Mic/Line ${n} gain`, 24, 0, 75, group),
      ]),
      choiceControl('reflevel4', 'Analog 5 level', 1, ['+13 dBu', '+19 dBu'], group),
      switchControl('hiz2', 'Inst/Line 3 Hi-Z', null, group),
    ],
    outputs: [{ id: 'out-ucx2', support: 'reported' }],
    stripSupport: 'notTested',
    mixLevelSupport: 'notTested',
    notice: null,
    sourceMaxDb: 6,
    mixMaxDb: 0,
    keepsMix: true,
    live: true,
    canRestore: false,
  }
}

export const largeMixers = (): MixerState[] => [scarlett(), ucx2()]
