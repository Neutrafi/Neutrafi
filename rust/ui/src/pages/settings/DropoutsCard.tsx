import { useEffect, useState } from 'react'
import { PlatformNote } from '@/components/apps/PlatformNote'
import * as diag from '@/lib/diagnosticsApi'
import type { DropoutCount, DropoutStatus } from '@/lib/diagnosticsApi'

/** How often the card re-reads the counts while it is on screen. */
export const DROPOUT_POLL_MS = 3000

const KINDS: ReadonlyArray<{ key: keyof DropoutCount; label: string }> = [
  { key: 'overloads', label: 'Overloads' },
  { key: 'underruns', label: 'Underruns' },
  { key: 'lateBlocks', label: 'Late blocks' },
  { key: 'refusedBlocks', label: 'Refused blocks' },
  { key: 'panics', label: 'Failures' },
]

function launchedText(launchedAt: string): string {
  const date = new Date(launchedAt)
  return Number.isNaN(date.getTime()) ? '' : ` Counting since ${date.toLocaleString()}.`
}

/**
 * Audio dropout counts since launch. Polls while the card is mounted and the
 * page is visible; the interval stops when the Diagnostics section unmounts
 * or the window is hidden.
 */
export function DropoutsCard() {
  const [status, setStatus] = useState<DropoutStatus | null>(null)
  const [failed, setFailed] = useState(false)

  useEffect(() => {
    let timer: number | undefined
    let active = true
    const read = () => {
      diag.diagnosticsDropouts().then(
        (next) => {
          if (!active) return
          setStatus(next)
          setFailed(false)
        },
        () => {
          if (active) setFailed(true)
        },
      )
    }
    const stop = () => {
      if (timer !== undefined) {
        window.clearInterval(timer)
        timer = undefined
      }
    }
    const start = () => {
      if (timer !== undefined) return
      read()
      timer = window.setInterval(read, DROPOUT_POLL_MS)
    }
    const onVisibilityChange = () => {
      if (document.visibilityState === 'hidden') stop()
      else start()
    }
    onVisibilityChange()
    document.addEventListener('visibilitychange', onVisibilityChange)
    return () => {
      active = false
      stop()
      document.removeEventListener('visibilitychange', onVisibilityChange)
    }
  }, [])

  const counts = status?.counts ?? null
  const available = status?.available ?? false
  // No zero for a count the system cannot know.
  const kinds = KINDS.filter(({ key }) => counts !== null && counts[key] !== null)
  const countsOverloads = kinds.some(({ key }) => key === 'overloads')
  const countsUnderruns = kinds.some(({ key }) => key === 'underruns')
  const countsBlocks = kinds.some(({ key }) => key === 'lateBlocks')
  const total = counts ? kinds.reduce((sum, { key }) => sum + (counts[key] ?? 0), 0) : 0

  return (
    <section
      className="nf-card flex flex-col gap-3 p-5"
      aria-labelledby="dropouts-title"
      data-testid="dropouts-card"
    >
      <div>
        <p className="nf-eyebrow">Audio</p>
        <h3 id="dropouts-title" className="mt-1 text-[14px] font-semibold">
          Dropouts since launch
        </h3>
        <p className="mt-0.5 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
          {countsOverloads && 'Overloads: Core Audio missed a processing deadline. '}
          {countsUnderruns &&
            'Underruns: the audio callback ran short of input and played silence. '}
          {countsBlocks &&
            'Late blocks: the Windows effect took longer over a block than the block lasts. Refused blocks: it got a block it could not process and played silence. Windows does not tell the effect about underruns. '}
          Failures: an audio callback failed and you heard the original sound. A line is written to
          the log once a minute when a count changes.
          {status ? launchedText(status.launchedAt) : ''}
        </p>
      </div>
      {failed && (
        <p role="alert" className="text-[12px] text-[var(--nf-color-feedback-warning)]">
          Could not read the dropout counts.
        </p>
      )}
      {status && !available && <PlatformNote>Not available on this platform yet.</PlatformNote>}
      {counts && (
        <>
          <dl className="grid auto-cols-fr grid-flow-col gap-3">
            {kinds.map(({ key, label }) => (
              <div
                key={key}
                className="flex flex-col gap-0.5 rounded-[var(--nf-radius-control)] border border-[var(--nf-color-border-subtle)] px-3 py-2"
              >
                <dt className="text-[11px] text-[var(--nf-color-text-secondary)]">{label}</dt>
                <dd
                  className="text-[18px] font-semibold tabular-nums"
                  data-testid={`dropouts-${key}`}
                >
                  {counts[key]}
                </dd>
              </div>
            ))}
          </dl>
          {total === 0 && (
            <p className="text-[11px] text-[var(--nf-color-text-secondary)]">
              {countsUnderruns ? 'No dropouts so far.' : 'Nothing counted so far.'}
            </p>
          )}
        </>
      )}
    </section>
  )
}
