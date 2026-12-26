import { useEffect, useState } from 'react'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { Button } from '@/components/ui/button'
import { savedFilesProblems } from '@/lib/configApi'
import { subscribeOutputNotices } from '@/lib/outputsApi'

/**
 * Says that saved settings were damaged or cannot be saved. It stays until it is
 * closed or the problem is over, unlike the short notice at the top.
 */
export function SavedFilesNotice() {
  const [problems, setProblems] = useState<string[]>([])
  const [closed, setClosed] = useState<string[]>([])

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | undefined
    const read = () => {
      savedFilesProblems()
        .then((next) => {
          if (cancelled) return
          setProblems(next)
          // A problem that is over and comes back is shown again.
          setClosed((previous) => previous.filter((text) => next.includes(text)))
        })
        .catch(() => undefined)
    }
    void subscribeOutputNotices(read).then((off) => {
      if (cancelled) return off()
      unlisten = off
      read()
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])

  const shown = problems.filter((text) => !closed.includes(text))
  if (shown.length === 0) return null
  return (
    <div role="alert" className="mx-4 mt-3" data-testid="saved-files-notice">
      <PlatformNote
        tone="warning"
        title="There is a problem with your saved settings"
        actions={
          <Button variant="secondary" size="sm" onClick={() => setClosed(problems)}>
            Dismiss
          </Button>
        }
      >
        {shown.map((text) => (
          <span key={text} className="block">
            {text}
          </span>
        ))}
      </PlatformNote>
    </div>
  )
}
