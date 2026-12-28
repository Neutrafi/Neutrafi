import { Button } from '@/components/ui/button'
import { Slider } from '@/components/ui/slider'
import { useCorrection } from '@/hooks/useCorrection'
import {
  BUILT_IN_ORIGIN,
  TRANSLATION_DEVICES,
  USER_FILE_DEVICE_ID,
  formatDb,
  playingName,
  type EmulationControls,
} from '@/lib/emulation'
import { cn } from '@/lib/utils'
import type { CorrectionSnapshot } from '@/types'
import { DeviceArt } from './DeviceArt'

/** What plays, the correction before and after, and the emulation level. */
export function NowPlaying({
  controls,
  correction,
  matchDb,
  disabled,
  onLevel,
}: {
  controls: EmulationControls
  /** What the playing output corrects, or null until it is known. */
  correction: CorrectionSnapshot | null
  matchDb: number
  disabled: boolean
  onLevel: (levelDb: number) => void
}) {
  const { bypassed, latchBypass, releaseBypass } = useCorrection()
  const { device, levelDb } = controls
  const name = playingName(controls)
  const isFile = device === USER_FILE_DEVICE_ID
  const summary =
    device === null
      ? 'Nothing is emulated.'
      : isFile
        ? null
        : TRANSLATION_DEVICES.find((candidate) => candidate.id === device)?.summary
  const reason = !correction
    ? null
    : (correction.correctionError ??
      (correction.stageCount === 0 ? 'This output has no correction.' : null))
  const noCorrection = !correction || reason !== null

  return (
    <fieldset
      disabled={disabled}
      aria-label="Now playing"
      className={cn('nf-card flex min-w-0 flex-col px-6 pb-4 pt-5', disabled && 'opacity-55')}
    >
      <div className="flex items-start gap-4">
        <div className="min-w-0 flex-1">
          <h2
            title={name}
            className="truncate text-[44px] font-semibold leading-[52px] tracking-[-0.03em]"
          >
            {name}
          </h2>
          {summary && <p className="mt-1.5 text-[15px] leading-5">{summary}</p>}
          {device !== null && (
            <p className="mt-1.5 text-[12.5px] leading-[18px] text-[var(--nf-color-text-secondary)]">
              {isFile ? 'Your file' : BUILT_IN_ORIGIN}
            </p>
          )}
        </div>
        <DeviceArt device={device} strokeWidth={2} className="h-[132px] w-[220px] shrink-[2]" />
      </div>

      <div className="mt-auto flex flex-wrap items-center gap-x-5 gap-y-2 pt-3">
        <div
          role="group"
          aria-label="Correction before and after"
          className="grid h-14 w-full max-w-[360px] grid-cols-2 rounded-full bg-[var(--nf-color-surface-sunken)] p-1 shadow-[var(--nf-inset-recess)]"
        >
          {[
            ['Before', true],
            ['After', false],
          ].map(([label, before]) => {
            const selected = !noCorrection && bypassed === before
            return (
              <button
                key={String(label)}
                type="button"
                aria-pressed={selected}
                aria-describedby="emulation-before-after-note"
                disabled={noCorrection}
                onClick={before ? latchBypass : releaseBypass}
                className={cn(
                  'rounded-full text-[18px] font-semibold disabled:opacity-45',
                  selected ? 'nf-accent-fill' : 'text-[var(--nf-color-text-secondary)]',
                )}
              >
                {label}
              </button>
            )
          })}
        </div>
        <p
          id="emulation-before-after-note"
          className="text-[12.5px] text-[var(--nf-color-text-secondary)]"
        >
          {reason ?? 'Correction, level-matched'}
        </p>
      </div>

      <div className="mt-4 flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-[var(--nf-ink-line)] pt-3">
        <span className="text-[13.5px] font-semibold" aria-hidden="true">
          Emulation level
        </span>
        <div className="min-w-[140px] flex-1">
          <Slider
            min={-6}
            max={6}
            step={0.1}
            value={[levelDb]}
            disabled={disabled || device === null}
            onValueChange={([value]) => onLevel(value)}
            thumbLabel="Emulation level"
            className="h-7"
          />
          <div className="flex justify-between text-[11px] leading-3 text-[var(--nf-color-text-tertiary)]">
            <span>−6</span>
            <span>+6</span>
          </div>
        </div>
        <span className="min-w-[56px] text-[13.5px] font-semibold tabular-nums">
          {formatDb(levelDb)}
        </span>
        {device !== null && (
          <span className="text-[12.5px] tabular-nums text-[var(--nf-color-text-secondary)]">
            Level match {formatDb(matchDb)}
          </span>
        )}
        <Button
          variant="secondary"
          className="ml-auto"
          disabled={device === null}
          onClick={() => onLevel(0)}
        >
          Reset level
        </Button>
      </div>
    </fieldset>
  )
}
