import { useCallback, useEffect, useState } from 'react'
import { getConfig, setConfigSection } from '@/lib/configApi'
import {
  eqOnlineMatch,
  eqOnlineSources,
  type OnlineHit,
  type OnlineSource,
} from '@/lib/eqOnlineApi'
import { messageOf } from '@/lib/utils'

export interface OnlineHeadphones {
  source: OnlineSource | null
  /** Null until the config is read. */
  enabled: boolean | null
  /** The headphone the output on screen is named after, from the saved list. */
  connected: OnlineHit | null
  error: string | null
  turnOn: () => Promise<void>
  /** Read the list again, after a search has downloaded it. */
  refresh: () => void
}

/** Online headphone search as the page sees it. Nothing here uses the network. */
export function useOnlineHeadphones(outputName: string | undefined): OnlineHeadphones {
  const [source, setSource] = useState<OnlineSource | null>(null)
  const [enabled, setEnabled] = useState<boolean | null>(null)
  const [match, setMatch] = useState<{ name: string; hit: OnlineHit | null } | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [revision, setRevision] = useState(0)

  useEffect(() => {
    let cancelled = false
    Promise.all([eqOnlineSources(), getConfig()]).then(
      ([list, snapshot]) => {
        if (cancelled) return
        setSource(list[0] ?? null)
        setEnabled(snapshot.config.eq.online_search)
      },
      (e: unknown) => {
        if (!cancelled) setError(messageOf(e))
      },
    )
    return () => {
      cancelled = true
    }
  }, [revision])

  const sourceId = source?.id
  useEffect(() => {
    if (!sourceId || !outputName) return
    let cancelled = false
    eqOnlineMatch(sourceId, outputName).then(
      (hit) => {
        if (!cancelled) setMatch({ name: outputName, hit })
      },
      () => {
        // Without a match the page only shows no row for it.
      },
    )
    return () => {
      cancelled = true
    }
  }, [sourceId, outputName, revision])

  const turnOn = useCallback(async () => {
    setError(null)
    try {
      const snapshot = await setConfigSection('eq', { online_search: true })
      setEnabled(snapshot.config.eq.online_search)
    } catch (e: unknown) {
      setError(messageOf(e))
    }
  }, [])
  const refresh = useCallback(() => setRevision((value) => value + 1), [])

  return {
    source,
    enabled,
    connected: match && match.name === outputName ? match.hit : null,
    error,
    turnOn,
    refresh,
  }
}
