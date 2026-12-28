import { CircleAlert } from 'lucide-react'
import type { ReactNode } from 'react'
import { PAGE_TITLE, SoundHeader } from '@/components/eq/SoundHeader'
import { ResponseCurve } from '@/components/ResponseCurve'
import { Slider } from '@/components/ui/slider'
import {
  formatTargetDb,
  presetById,
  TARGET_PRESETS,
  TARGET_RANGES,
  targetResponsePoints,
  type TargetPresetId,
  type TargetValues,
} from '@/lib/target'
import { cn } from '@/lib/utils'
import type { ResponsePoint } from '@/types'
import { TARGET_COLUMNS, TARGET_LIST, TARGET_LIST_BOX, TargetRow } from './TargetRow'

export interface PresetTargetProps {
  targetPreset: TargetPresetId
  targetValues: TargetValues
  targetPoints: ResponsePoint[]
  /** Why the last change of the target was not saved. */
  targetError?: string | null
  onTargetPreset: (id: TargetPresetId) => void
  onTargetValues: (values: TargetValues) => void
}

/** The Target page without a room correction: the presets, kept as you change them. */
export function PresetTarget({
  targetPreset,
  targetValues,
  targetPoints,
  targetError,
  onTargetPreset,
  onTargetValues,
  outputName,
  viewSwitch,
  soundNotice,
}: PresetTargetProps & {
  /** The output whose target this is, when it is known. */
  outputName?: string
  viewSwitch: ReactNode
  soundNotice?: ReactNode
}) {
  const preset = presetById(targetPreset)
  return (
    <>
      <SoundHeader
        title={<h1 className={cn(PAGE_TITLE, 'truncate')}>{preset.name}</h1>}
        viewSwitch={viewSwitch}
      />
      {soundNotice}
      {targetError && (
        <p role="alert" className="nf-note" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          The target could not be saved: {targetError}
        </p>
      )}
      <div className={TARGET_COLUMNS}>
        <div className={TARGET_LIST_BOX}>
          <section className={cn(TARGET_LIST, 'overflow-y-auto')} aria-label="Targets">
            <div className="flex flex-col gap-px" role="group" aria-label="Target presets">
              {TARGET_PRESETS.map((item) => (
                <TargetRow
                  key={item.id}
                  name={item.name}
                  points={targetResponsePoints(item.values)}
                  pressed={item.id === targetPreset}
                  onClick={() => onTargetPreset(item.id)}
                />
              ))}
            </div>
            <div className="mt-auto flex flex-col gap-2 border-t border-[var(--nf-ink-line)] px-1.5 pt-2.5">
              <p className="text-[12px] leading-4">{preset.description}</p>
              <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
                Our own parametric target curve, generated from Neutrafi coefficients. No published
                target points are bundled. The curve is not a lab-accurate measurement.
              </p>
              <p className="nf-meta">105 Hz shelf · 1 kHz tilt · 10 kHz shelf</p>
            </div>
          </section>
        </div>

        <div className="flex min-w-0 flex-col gap-3">
          <section className="nf-card flex flex-1 flex-col !p-4" aria-label="Curve">
            <div className="relative min-h-[220px] flex-1">
              <div className="absolute inset-0">
                <ResponseCurve
                  response={targetPoints}
                  height="100%"
                  showLegend={false}
                  ariaLabel="Target curve"
                />
              </div>
            </div>
            <div className="mt-2 flex flex-wrap items-center justify-between gap-2">
              <span className="nf-meta">0 dB at 1 kHz</span>
              <span className="nf-meta">
                {targetValues.earGainDb > 0
                  ? `Ear gain +${targetValues.earGainDb.toFixed(1)} dB @ 3 kHz`
                  : 'No ear gain'}
              </span>
            </div>
          </section>

          <section
            className="nf-card grid grid-cols-[repeat(auto-fit,minmax(160px,1fr))] gap-5 !px-4 !py-3"
            aria-label="Fine-tune"
          >
            <FineTune
              label="Bass"
              value={targetValues.bassDb}
              {...TARGET_RANGES.bassDb}
              onChange={(bassDb) => onTargetValues({ ...targetValues, bassDb })}
              format={(value) => `${formatTargetDb(value)} dB`}
              hint="105 Hz low shelf · Q 0.70"
            />
            <FineTune
              label="Tilt"
              value={targetValues.tiltDb}
              {...TARGET_RANGES.tiltDb}
              onChange={(tiltDb) => onTargetValues({ ...targetValues, tiltDb })}
              format={(value) => `${formatTargetDb(value)} dB @ 20k`}
              hint="1 kHz-anchored tilt"
            />
            <FineTune
              label="Treble"
              value={targetValues.trebleDb}
              {...TARGET_RANGES.trebleDb}
              onChange={(trebleDb) => onTargetValues({ ...targetValues, trebleDb })}
              format={(value) => `${formatTargetDb(value)} dB`}
              hint="10 kHz high shelf · Q 0.70"
            />
          </section>

          <p className="nf-card !px-4 !py-3 text-[12px] text-[var(--nf-color-text-secondary)]">
            {outputName
              ? `The target of ${outputName}. Changes are kept as you make them.`
              : 'Changes are kept as you make them.'}
          </p>
        </div>
      </div>
    </>
  )
}

function FineTune({
  label,
  value,
  min,
  max,
  onChange,
  format,
  hint,
}: {
  label: string
  value: number
  min: number
  max: number
  onChange: (value: number) => void
  format: (value: number) => string
  hint: string
}) {
  const id = `target-${label.toLowerCase()}`
  return (
    <div>
      <div className="flex items-baseline justify-between gap-2">
        <label className="text-[13px] font-semibold" htmlFor={id}>
          {label}
        </label>
        <span className="text-[12.5px] tabular-nums text-[var(--nf-color-text-secondary)]">
          {format(value)}
        </span>
      </div>
      <Slider
        id={id}
        min={min}
        max={max}
        step={0.5}
        value={[value]}
        onValueChange={([next]) => onChange(next)}
        thumbLabel={label}
        className="mt-1.5"
      />
      <p className="nf-meta mt-1.5">{hint}</p>
    </div>
  )
}
