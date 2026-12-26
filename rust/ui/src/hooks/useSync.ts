import { useSyncExternalStore } from 'react'
import { subscribe } from '@/lib/api'
import { SYNC_EVENT, syncState, type SyncState } from '@/lib/syncApi'
import { messageOf } from '@/lib/utils'

/**
 * The state of sync, the same one for every view of this window. The app owns
 * it; each change arrives whole with an event.
 */
interface Snapshot {
  state: SyncState | null
  error: string | null
}

const NOTHING: Snapshot = { state: null, error: null }
let snapshot = NOTHING
let stop: (() => void) | null = null
const listeners = new Set<() => void>()

function publish(next: Snapshot): void {
  snapshot = next
  listeners.forEach((listener) => listener())
}

function start(): () => void {
  let over = false
  let off: (() => void) | undefined
  let heard = false
  subscribe<SyncState>(SYNC_EVENT, (state) => {
    heard = true
    if (!over) publish({ state, error: null })
  }).then(
    (unlisten) => {
      if (over) unlisten()
      else off = unlisten
    },
    () => {
      // Without events the state that was read below stays.
    },
  )
  syncState().then(
    (state) => {
      // An event that came in the meantime is newer.
      if (!over && !heard) publish({ state, error: null })
    },
    (error: unknown) => {
      if (over || heard) return
      publish({ state: null, error: messageOf(error) })
    },
  )
  return () => {
    over = true
    off?.()
  }
}

function listen(listener: () => void): () => void {
  listeners.add(listener)
  stop ??= start()
  return () => {
    listeners.delete(listener)
    if (listeners.size > 0) return
    stop?.()
    stop = null
    snapshot = NOTHING
  }
}

/** Read the state again after it could not be read. */
export function retrySync(): void {
  if (!stop) return
  stop()
  publish(NOTHING)
  stop = start()
}

export const useSync = (): Snapshot => useSyncExternalStore(listen, () => snapshot)
