import { useCallback, useEffect, useId, useState } from 'react'
import * as api from '../lib/api'
import { upsertEntry } from '../lib/eqLibrary'
import { onTrayEvent, TRAY_EVENTS } from '../popover/trayApi'
import type { EqLibraryDraft, EqLibraryEntry } from '../types'
import { messageOf } from '../lib/utils'

/** The top bar and the page name the same EQ, so a change in one is read by the other. */
const CHANGED_EVENT = 'neutrafi:eq-library-changed'

/** The saved and imported EQs. Mutations rethrow after showing `error`. */
export function useEqLibrary() {
  const [entries, setEntries] = useState<EqLibraryEntry[]>([])
  const [unreadable, setUnreadable] = useState(0)
  const [error, setError] = useState<string | null>(null)
  const [loaded, setLoaded] = useState(false)
  const self = useId()

  useEffect(() => {
    let cancelled = false
    const load = () =>
      api
        .eqLibraryList()
        .then((list) => {
          if (cancelled) return
          setEntries(list.entries)
          setUnreadable(list.unreadable)
          setLoaded(true)
        })
        .catch((caught: unknown) => {
          if (!cancelled) setError(messageOf(caught))
        })
    void load()
    const onChanged = (event: Event) => {
      if ((event as CustomEvent<string>).detail !== self) void load()
    }
    window.addEventListener(CHANGED_EVENT, onChanged)
    // Sync and a restored backup add entries while the page is open.
    const off = onTrayEvent(TRAY_EVENTS.profileChanged, () => void load())
    return () => {
      cancelled = true
      window.removeEventListener(CHANGED_EVENT, onChanged)
      void off.then((unlisten) => unlisten())
    }
  }, [self])

  const run = useCallback(
    async <T>(action: () => Promise<T>): Promise<T> => {
      try {
        const result = await action()
        setError(null)
        window.dispatchEvent(new CustomEvent(CHANGED_EVENT, { detail: self }))
        return result
      } catch (caught) {
        setError(messageOf(caught))
        throw caught
      }
    },
    [self],
  )

  const save = useCallback(
    (draft: EqLibraryDraft) =>
      run(async () => {
        const saved = await api.eqLibrarySave(draft)
        setEntries((previous) => upsertEntry(previous, saved))
        return saved
      }),
    [run],
  )

  const rename = useCallback(
    (entry: EqLibraryEntry, name: string) =>
      run(async () => {
        const saved = await api.eqLibraryRename(entry.id, name)
        setEntries((previous) => upsertEntry(previous, saved))
        return saved
      }),
    [run],
  )

  const remove = useCallback(
    (entry: EqLibraryEntry) =>
      run(async () => {
        await api.eqLibraryDelete(entry.id)
        setEntries((previous) => previous.filter((row) => row.id !== entry.id))
      }),
    [run],
  )

  return { entries, unreadable, error, loaded, save, rename, remove }
}
