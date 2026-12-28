import { useMemo, useRef, useState, type ReactNode } from 'react'
import { Check } from 'lucide-react'
import { ResponseCurve } from '@/components/ResponseCurve'
import { Button } from '@/components/ui/button'
import { correctionPreviewPoints } from '@/lib/headphone'
import { FLAT_PROFILE_ID } from '@/lib/profiles'
import { messageOf } from '@/lib/utils'
import type { HeadphoneCorrection } from '@/types'

/** The curve of one correction and, under it, what the numbers in it say. */
export function CorrectionCurve({
  correction,
  facts,
  label = 'Headphone correction',
}: {
  correction: HeadphoneCorrection
  /** What comes first in the line under the curve. */
  facts: string[]
  label?: string
}) {
  // The curve is the shape of the filters; the preamp is said in words.
  const points = useMemo(
    () => correctionPreviewPoints({ ...correction, preampDb: 0 }),
    [correction],
  )
  const boost = points.reduce((most, point) => Math.max(most, point.db), 0)
  const drop = -correction.preampDb
  const line = [
    ...facts,
    boost >= 0.05 ? `up to +${boost.toFixed(1)} dB` : '',
    drop >= 0.05 ? `the volume drops by ${drop.toFixed(1)} dB` : '',
  ].filter(Boolean)

  return (
    <>
      <div className="relative mt-3 min-h-[180px] flex-1">
        <div className="absolute inset-0">
          <ResponseCurve
            response={points}
            height="100%"
            showLegend={false}
            showNodes={false}
            ariaLabel={label}
          />
        </div>
      </div>
      <p className="mt-2 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)] tabular-nums">
        {line.join(' · ')}
      </p>
      {correction.kind !== 'parametric' && (
        <p className="text-[11.5px] leading-4 text-[var(--nf-color-text-tertiary)]">
          {correction.points.length} points of a curve. Ten filters follow it, up to ±20 dB.
        </p>
      )}
    </>
  )
}

export function PanelTitle({ children }: { children: string }) {
  return (
    <h2
      className="truncate text-[22px] font-semibold leading-7 tracking-[-0.02em]"
      title={children}
    >
      {children}
    </h2>
  )
}

export function PanelFooter({ credits, children }: { credits?: ReactNode; children: ReactNode }) {
  return (
    <div className="mt-3 flex flex-wrap items-center justify-between gap-x-4 gap-y-3 border-t border-[var(--nf-color-border-subtle)] pt-3">
      <div className="min-w-0 flex-1 basis-[180px]">{credits}</div>
      <div className="flex min-w-0 flex-col items-end gap-2">{children}</div>
    </div>
  )
}

/**
 * "Use on <output>": saves the correction where it is not saved yet and turns it
 * on for the output on screen, in one step.
 */
export function UseButton({
  profileId,
  name,
  outputName,
  activeProfileId,
  save,
  onActivate,
}: {
  profileId: string
  name: string
  outputName: string
  activeProfileId: string | null
  /** Null when the profile is saved already. */
  save: (() => Promise<unknown>) | null
  onActivate: (profileId: string) => Promise<unknown>
}) {
  const running = useRef(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const on = activeProfileId === profileId

  const run = async (task: () => Promise<void>) => {
    // A second click arrives before the button is disabled.
    if (running.current) return
    running.current = true
    setBusy(true)
    setError(null)
    try {
      await task()
    } catch (e: unknown) {
      setError(messageOf(e))
    } finally {
      running.current = false
      setBusy(false)
    }
  }

  const use = () =>
    run(async () => {
      if (save) await save()
      try {
        await onActivate(profileId)
      } catch (e: unknown) {
        throw new Error(`${name} is saved, but it could not be turned on: ${messageOf(e)}`, {
          cause: e,
        })
      }
    })

  return (
    <>
      {on ? (
        <div className="flex items-center gap-3">
          <p role="status" className="flex items-center gap-1.5 text-[13px] font-semibold">
            <Check className="h-4 w-4 shrink-0" aria-hidden="true" />
            On for {outputName}
          </p>
          <Button
            variant="ghost"
            size="sm"
            disabled={busy}
            onClick={() =>
              void run(async () => {
                await onActivate(FLAT_PROFILE_ID)
              })
            }
          >
            Turn off
          </Button>
        </div>
      ) : (
        <Button
          size="lg"
          className="max-w-[320px]"
          disabled={busy}
          title={`Use on ${outputName}`}
          onClick={() => void use()}
        >
          <span className="truncate">Use on {outputName}</span>
        </Button>
      )}
      {error && (
        <p role="alert" className="text-[12px] text-[var(--nf-color-feedback-danger)]">
          {error}
        </p>
      )}
    </>
  )
}
