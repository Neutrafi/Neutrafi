import { call } from './api'
import type { EqImport, HeadphoneCorrection } from '../types'

export interface OnlineSource {
  id: string
  name: string
  homepage: string
  description: string
  licenceName: string
  licenceUrl: string
  /** Headphones in the saved list, or null before the first download. */
  headphones: number | null
}

export type OnlineHeadphoneKind = 'overEar' | 'inEar' | 'onEar' | 'earbuds' | 'other'

export interface OnlineHit {
  id: string
  vendor: string
  model: string
  kind: OnlineHeadphoneKind
  corrections: number
}

export interface OnlineCorrection {
  id: string
  author: string
  details: string
  link: string | null
  correction: HeadphoneCorrection
  preview: EqImport
}

/** Source facts a saved profile keeps in its provenance entry. */
export interface OnlineAttribution {
  author: string
  details: string
  link: string | null
  sourceName: string
  sourceUrl: string
  licenceName: string
  licenceUrl: string
}

export const eqOnlineSources = (): Promise<OnlineSource[]> => call('eq_online_sources')

export const eqOnlineSearch = (sourceId: string, query: string): Promise<OnlineHit[]> =>
  call('eq_online_search', { sourceId, query })

export const eqOnlineCorrections = (
  sourceId: string,
  headphoneId: string,
): Promise<OnlineCorrection[]> => call('eq_online_corrections', { sourceId, headphoneId })
