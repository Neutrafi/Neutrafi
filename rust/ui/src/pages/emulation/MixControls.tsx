import { Minus, Plus } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { NumberInput } from '@/components/ui/number-input'
import { Switch } from '@/components/ui/switch'
import { MIN_EMULATION_OFFSET_DB, type EmulationControls, type Solo } from '@/lib/emulation'
import { cn } from '@/lib/utils'

const SOLO: ReadonlyArray<[Solo, string]> = [
  ['left', 'L'],
  ['both', 'Both'],
  ['right', 'R'],
]

/** Mono, one channel alone and the reference level. Mono and solo exclude each other. */
export function MixControls({
  controls,
  disabled,
  onChange,
}: {
  controls: EmulationControls
  disabled: boolean
  onChange: (patch: Partial<EmulationControls>) => void
}) {
  const { mono, solo, reference, referenceDb } = controls
  const setCut = (value: number) =>
    onChange({
      referenceDb: Math.min(-1, Math.max(MIN_EMULATION_OFFSET_DB, Math.round(value))),
    })

  return (
    <fieldset
      disabled={disabled}
      aria-label="Mono, solo and reference level"
      className={cn('flex min-w-0 flex-col justify-between gap-3', disabled && 'opacity-55')}
    >
      <div className="flex min-h-7 items-center justify-between gap-3">
        <label htmlFor="emulation-mono" className="text-[13.5px] font-semibold">
          Mono
        </label>
        <Switch
          id="emulation-mono"
          className="h-7 w-12 data-[state=checked]:[&>span]:translate-x-[22px] [&>span]:h-6 [&>span]:w-6"
          checked={mono}
          disabled={disabled}
          onCheckedChange={(value) => onChange({ mono: value, solo: 'both' })}
        />
      </div>

      <div>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-[13.5px] font-semibold" aria-hidden="true">
            Solo
          </span>
          <div className="nf-segmented nf-segmented-md" role="group" aria-label="Solo channel">
            {SOLO.map(([value, label]) => (
              <button
                key={value}
                type="button"
                className="nf-segment min-h-7 min-w-10"
                aria-pressed={solo === value}
                onClick={() => onChange({ solo: value, mono: value === 'both' ? mono : false })}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
        {solo !== 'both' && (
          <p className="mt-1 text-[12px] leading-4 text-[var(--nf-color-text-secondary)]">
            Solo is not a balance change.
          </p>
        )}
      </div>

      <div className="flex min-h-7 items-center justify-between gap-3">
        <label htmlFor="emulation-reference" className="text-[13.5px] font-semibold">
          Reference level
        </label>
        <Switch
          id="emulation-reference"
          className="h-7 w-12 data-[state=checked]:[&>span]:translate-x-[22px] [&>span]:h-6 [&>span]:w-6"
          checked={reference}
          disabled={disabled}
          onCheckedChange={(value) => onChange({ reference: value })}
        />
      </div>

      <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
        <div className="nf-control flex items-center gap-0.5 rounded-full p-0.5">
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label="Lower the reference level"
            onClick={() => setCut(referenceDb - 1)}
          >
            <Minus className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
          <NumberInput
            aria-label="Reference cut in dB"
            min={MIN_EMULATION_OFFSET_DB}
            max={-1}
            step={1}
            value={referenceDb}
            onCommit={setCut}
            className="h-7 w-11 !border-0 !bg-transparent !px-0 text-center text-[12.5px] font-semibold tabular-nums !shadow-none [appearance:textfield] [&::-webkit-inner-spin-button]:appearance-none"
          />
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label="Raise the reference level"
            onClick={() => setCut(referenceDb + 1)}
          >
            <Plus className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </div>
        <span className="text-[12px] text-[var(--nf-color-text-secondary)]">
          dB from your level
        </span>
      </div>
    </fieldset>
  )
}
