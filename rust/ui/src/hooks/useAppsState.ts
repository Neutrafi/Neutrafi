import { useCallback, useEffect, useRef, useState } from 'react'
import { getAppsState, subscribeAppsChanges, type AppsState } from '../lib/appsApi'
import { messageOf } from '../lib/utils'

/**
 * The app list, read on mount and again on every apps change, from wherever it
 * came. A hidden window waits until it shows again, and changes during a read
 * lead to one more read, never to several at once.
 */
export function useAppsState() {
  const [state, setState] = useState<AppsState | null>(null)
  const [error, setError] = useState<string | null>(null)
  const reload = useRef<() => Promise<void>>(async () => {})
  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | undefined
    let stale = false
    let reading: Promise<void> | null = null
    const read = async () => {
      while (stale && !cancelled) {
        stale = false
        try {
          const next = await getAppsState()
          if (cancelled) return
          setState(next)
          setError(null)
        } catch (caught) {
          // A failed read keeps the last list; the Apps tab shows the error.
          if (!cancelled) setError(messageOf(caught))
        }
      }
    }
    const refresh = () => {
      stale = true
      reading ??= read().finally(() => {
        reading = null
      })
      return reading
    }
    const onChange = () => {
      if (document.visibilityState === 'visible') void refresh()
      else stale = true
    }
    const onVisibility = () => {
      if (stale && document.visibilityState === 'visible') void refresh()
    }
    reload.current = refresh
    void refresh()
    document.addEventListener('visibilitychange', onVisibility)
    void subscribeAppsChanges(onChange).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      document.removeEventListener('visibilitychange', onVisibility)
      unlisten?.()
    }
  }, [])
  const refresh = useCallback(() => reload.current(), [])
  return { state, error, update: setState, refresh }
}
