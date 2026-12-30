import { useEffect, useState } from 'react'
import {
  checkForUpdates,
  dismissUpdate,
  getUpdateStatus,
  installUpdate,
  openReleasePage,
  subscribeUpdates,
  type UpdateStatus,
} from '@/lib/updatesApi'
import { messageOf } from '@/lib/utils'

/** The update state, kept current, and what the buttons do. */
export function useUpdate() {
  const [status, setStatus] = useState<UpdateStatus | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | undefined
    void subscribeUpdates((next) => {
      if (!cancelled) setStatus(next)
    }).then((off) => {
      if (cancelled) return off()
      unlisten = off
      getUpdateStatus().then(
        (next) => {
          if (!cancelled) setStatus(next)
        },
        (e: unknown) => {
          if (!cancelled) setError(messageOf(e))
        },
      )
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])

  const run = async (command: () => Promise<UpdateStatus | void>) => {
    setError(null)
    try {
      const next = await command()
      if (next) setStatus(next)
    } catch (e: unknown) {
      setError(messageOf(e))
    }
  }

  return {
    status,
    /** A command that did not get through; a failed check or install is in the status. */
    error,
    check: () => run(checkForUpdates),
    install: () => run(installUpdate),
    dismiss: () => run(dismissUpdate),
    openRelease: () => run(openReleasePage),
  }
}
