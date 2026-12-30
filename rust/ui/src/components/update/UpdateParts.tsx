/** The pieces that Home's notice and the Settings card share. */
import type { ReactNode } from 'react'
import { Button } from '@/components/ui/button'
import type { useUpdate } from '@/hooks/useUpdate'

type Update = ReturnType<typeof useUpdate>

/**
 * What can be done about a new version. A copy that cannot replace itself
 * downloads from the release page, which is where the notes are too.
 */
export function UpdateButtons({ update, children }: { update: Update; children?: ReactNode }) {
  const { status } = update
  if (!status?.available || status.installing) return null
  return (
    <>
      {status.canInstall ? (
        <>
          <Button size="sm" variant="ghost" onClick={() => void update.openRelease()}>
            What&apos;s new
          </Button>
          <Button size="sm" onClick={() => void update.install()}>
            Install and restart
          </Button>
        </>
      ) : (
        <Button size="sm" onClick={() => void update.openRelease()}>
          Download
        </Button>
      )}
      {status.installError && status.canInstall && (
        <Button size="sm" variant="secondary" onClick={() => void update.openRelease()}>
          Download
        </Button>
      )}
      {children}
    </>
  )
}

/** How far the install is, or why it or a command failed. */
export function UpdateProgress({ update }: { update: Update }) {
  const { status, error } = update
  const installing = status?.installing
  const failure = status?.installError ?? error
  if (installing) {
    const { downloaded, total } = installing
    const percent = total ? Math.min(100, Math.floor((downloaded * 100) / total)) : null
    const text =
      percent === 100
        ? 'Installing. Neutrafi restarts by itself.'
        : percent === null
          ? 'Downloading…'
          : `Downloading… ${percent} %`
    return (
      <span className="block">
        <span className="block">{text}</span>
        <span
          role="progressbar"
          aria-label="Update download"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={percent ?? undefined}
          className="nf-meter-track mt-1 block h-1.5 w-full"
        >
          <span className="nf-meter-fill" style={{ width: `${percent ?? 0}%` }} />
        </span>
      </span>
    )
  }
  if (!failure) return null
  return (
    <span role="alert" className="block text-[var(--nf-color-feedback-danger)]">
      {failure}
    </span>
  )
}
