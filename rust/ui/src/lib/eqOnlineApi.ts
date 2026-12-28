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

/** Downloads the list when it is missing or over 7 days old, so that a search does not wait. */
export const eqOnlinePrepare = (sourceId: string): Promise<void> =>
  call('eq_online_prepare', { sourceId })

export const eqOnlineSearch = (sourceId: string, query: string): Promise<OnlineHit[]> =>
  call('eq_online_search', { sourceId, query })

/** The headphone of a device name, from the saved list only. Never uses the network. */
export const eqOnlineMatch = (sourceId: string, deviceName: string): Promise<OnlineHit | null> =>
  call('eq_online_match', { sourceId, deviceName })

/** Opens the link of one correction in the system browser. */
export const eqOnlineOpenLink = (correctionId: string): Promise<void> =>
  call('eq_online_open_link', { correctionId })

export const eqOnlineCorrections = (
  sourceId: string,
  headphoneId: string,
): Promise<OnlineCorrection[]> => call('eq_online_corrections', { sourceId, headphoneId })
