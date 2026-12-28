import { useEffect, useSyncExternalStore } from 'react'
import * as api from '../lib/api'
import { IDLE_EMULATION } from '../lib/emulation'
import type { EmulationSettings, EmulationSnapshot } from '../types'

/**
 * Shared Emulation-stage state. Module-level so the header pill and the Emulation
 * pages see the same override. The desktop is the source of truth: every
 * surface refetches on `emulation://changed`, and on `audio://changed` because
 * stopping processing ends the override.
 */
let snapshot: EmulationSnapshot = {
  settings: IDLE_EMULATION,
  active: false,
  live: false,
  matchDb: 0,
}
let generation = 0
const listeners = new Set<() => void>()

function publish(next: EmulationSnapshot) {
  snapshot = next
  listeners.forEach((listener) => listener())
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

function refresh(): Promise<void> {
  const request = ++generation
  return api.emulationGet().then(
    (next) => {
      if (request === generation) publish(next)
    },
    () => {
      // Older backends have no Emulation stage; stay on the plain path.
    },
  )
}

/** Ask the stage to play `settings`. Rejects with the backend error. */
async function setEmulation(settings: EmulationSettings): Promise<EmulationSnapshot> {
  const request = ++generation
  const active = settings.mix !== 'stereo' || settings.offsetDb !== 0 || settings.device !== null
  publish({ ...snapshot, settings, active })
  try {
    const next = await api.emulationSet(settings)
    if (request === generation) publish(next)
    return next
  } catch (error) {
    void refresh()
    throw error
  }
}

async function clearEmulation(): Promise<void> {
  const request = ++generation
  try {
    const next = await api.emulationClear()
    if (request === generation) publish(next)
  } catch {
    void refresh()
  }
}

export function useEmulation() {
  const current = useSyncExternalStore(subscribe, () => snapshot)

  useEffect(() => {
    void refresh()
    let disposed = false
    const offs: Array<() => void> = []
    void (async () => {
      try {
        for (const event of ['emulation://changed', 'audio://changed']) {
          const off = await api.subscribe(event, () => void refresh())
          if (disposed) off()
          else offs.push(off)
        }
      } catch {
        // Browser preview and the mock backend have no Tauri event bridge.
      }
    })()
    return () => {
      disposed = true
      offs.forEach((off) => off())
    }
  }, [])

  return { ...current, set: setEmulation, clear: clearEmulation }
}
