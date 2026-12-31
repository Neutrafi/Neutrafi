import type { Control, MixSource, Support } from '../mixerApi'

type Where = Partial<Pick<Control, 'source' | 'support' | 'group' | 'confirm'>>

const base = (id: string, name: string, where: Where) => ({
  id,
  name,
  source: null,
  support: 'reported' as Support,
  group: null,
  confirm: false,
  ...where,
})

export function switchControl(
  id: string,
  name: string,
  on: boolean | null,
  where: Where = {},
): Control {
  return { ...base(id, name, where), kind: 'switch', on }
}

export function levelControl(
  id: string,
  name: string,
  db: number | null,
  min: number,
  max: number,
  where: Where = {},
): Control {
  return { ...base(id, name, where), kind: 'level', db, min, max }
}

export function choiceControl(
  id: string,
  name: string,
  option: number | null,
  options: string[],
  where: Where = {},
): Control {
  return { ...base(id, name, where), kind: 'choice', option, options }
}

/** A source of which nothing is known yet, with a pan, a mute and a solo. */
export function source(name: string, stereo: boolean, mixes: number): MixSource {
  return {
    name,
    stereo,
    pan: true,
    mute: true,
    solo: true,
    cells: Array.from({ length: mixes }, () => ({
      levelDb: null,
      pan: null,
      muted: null,
      soloed: null,
      absent: false,
    })),
  }
}
