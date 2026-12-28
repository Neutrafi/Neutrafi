import { ChevronLeft, ChevronRight, Plus, Trash2 } from 'lucide-react'
import { useId, useState } from 'react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { isStepEvent, parseNumberDraft } from '@/components/ui/number-input'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import {
  canAddBand,
  clampField,
  EQ_LIMITS,
  fieldRange,
  KIND_NAMES,
  kindUsesGain,
  type Field,
} from '@/lib/eqGraph'
import { CHANNELS, type Channel, type FilterKind, type ParametricBand } from '@/types'

const CHANNEL_NAMES: Record<Channel, string> = {
  both: 'Both',
  left: 'Left',
  right: 'Right',
}

interface BandRowProps {
  bands: ParametricBand[]
  /** Null only while there are no bands. */
  selected: number | null
  onSelect: (index: number) => void
  onAdd: () => void
  onChange: (index: number, patch: Partial<ParametricBand>) => void
  onRemove: (index: number) => void
}

/** The selected band under the graph, with the way to the other bands. */
export function BandRow({ bands, selected, onSelect, onAdd, onChange, onRemove }: BandRowProps) {
  const index = selected ?? 0
  const band = selected === null ? null : bands[selected]
  const full = !canAddBand(bands.length)

  return (
    <section
      className="nf-card flex flex-wrap items-center gap-x-3 gap-y-3 !px-3 !pb-3.5 !pt-2"
      aria-label="Selected band"
      data-testid="eq-inspector"
    >
      {band ? (
        <>
          <div className="flex items-center gap-1">
            <Step
              label="Previous band"
              Icon={ChevronLeft}
              can={index > 0}
              run={() => onSelect(index - 1)}
            />
            <h3 className="min-w-[86px] text-center text-[13px] font-semibold tabular-nums">
              Band {index + 1} of {bands.length}
            </h3>
            <Step
              label="Next band"
              Icon={ChevronRight}
              can={index < bands.length - 1}
              run={() => onSelect(index + 1)}
            />
          </div>
          <label className="flex w-[128px] flex-col gap-0.5 text-[11px] text-muted-foreground">
            Type
            <Select
              value={band.kind}
              onValueChange={(value) => onChange(index, { kind: value as FilterKind })}
            >
              <SelectTrigger aria-label="Type" className="h-[30px] text-[12px]">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {(Object.keys(KIND_NAMES) as FilterKind[]).map((kind) => (
                  <SelectItem key={kind} value={kind}>
                    {KIND_NAMES[kind]}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </label>
          <NumberField
            key={`${index}-f`}
            label="Frequency"
            unit="Hz"
            field="frequencyHz"
            value={band.frequencyHz}
            step={1}
            decimals={band.frequencyHz >= 100 ? 0 : 1}
            onCommit={(frequencyHz) => onChange(index, { frequencyHz })}
            className="w-[100px]"
          />
          <NumberField
            key={`${index}-g`}
            label="Gain"
            unit="dB"
            field="gainDb"
            value={band.gainDb}
            step={0.1}
            decimals={1}
            disabled={!kindUsesGain(band.kind)}
            note={
              kindUsesGain(band.kind)
                ? undefined
                : 'This filter type has no gain; it only shapes frequency and Q.'
            }
            onCommit={(gainDb) => onChange(index, { gainDb })}
            className="w-[92px]"
          />
          <NumberField
            key={`${index}-q`}
            label="Q"
            unit=""
            field="q"
            value={band.q}
            step={0.01}
            decimals={2}
            onCommit={(q) => onChange(index, { q })}
            className="w-[76px]"
          />
          <label className="flex w-[96px] flex-col gap-0.5 text-[11px] text-muted-foreground">
            Channels
            <Select
              value={band.channel}
              onValueChange={(value) => onChange(index, { channel: value as Channel })}
            >
              <SelectTrigger aria-label="Channels" className="h-[30px] text-[12px]">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {CHANNELS.map((item) => (
                  <SelectItem key={item.value} value={item.value}>
                    {CHANNEL_NAMES[item.value]}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </label>
          <label className="flex min-h-7 items-center gap-2 self-end text-[12.5px]">
            <Switch
              checked={band.enabled}
              aria-label="Band enabled"
              onCheckedChange={(enabled) => onChange(index, { enabled })}
            />
            <span className="w-6">{band.enabled ? 'On' : 'Off'}</span>
          </label>
          <Button
            variant="secondary"
            size="icon"
            className="self-end hover:text-[var(--nf-color-feedback-danger)]"
            aria-label="Remove band"
            title="Remove band"
            onClick={() => onRemove(index)}
          >
            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </>
      ) : (
        <p className="py-2.5 text-[12px] text-muted-foreground">
          No bands yet. Double-click the graph or press + to start shaping the sound.
        </p>
      )}
      <Button
        variant="secondary"
        className="ml-auto self-end"
        disabled={full}
        title={full ? `At most ${EQ_LIMITS.maxBands} bands` : undefined}
        onClick={onAdd}
      >
        <Plus className="h-3.5 w-3.5" aria-hidden="true" />
        Add band
      </Button>
    </section>
  )
}

function Step({
  label,
  Icon,
  can,
  run,
}: {
  label: string
  Icon: typeof ChevronLeft
  can: boolean
  run: () => void
}) {
  return (
    // Not `disabled`: the last step would take the focus away from the button.
    <Button
      variant="secondary"
      size="icon"
      className="aria-disabled:opacity-45"
      aria-label={label}
      title={label}
      aria-disabled={!can}
      onClick={can ? run : undefined}
    >
      <Icon className="h-4 w-4" aria-hidden="true" />
    </Button>
  )
}

interface NumberFieldProps {
  label: string
  unit: string
  field: Field
  value: number
  step: number
  decimals: number
  disabled?: boolean
  /** Why the field is off. */
  note?: string
  className: string
  onCommit: (value: number) => void
}

/** Typed text applies on Enter or blur, a step at once. Out-of-range values are clamped and the limit is shown. */
function NumberField({
  label,
  unit,
  field,
  value,
  step,
  decimals,
  disabled,
  note,
  className,
  onCommit,
}: NumberFieldProps) {
  const id = useId()
  const [low, high] = fieldRange(field)
  const shown = Number(value.toFixed(decimals)).toString()
  const [draft, setDraft] = useState<string | null>(null)
  const [clampNote, setClampNote] = useState<string | null>(null)

  const check = (text: string) => {
    const result = clampField(field, parseNumberDraft(text) ?? NaN)
    setClampNote(
      result.valid && result.clamped ? `Limit ${low} to ${high}${unit ? ` ${unit}` : ''}` : null,
    )
    return result
  }
  const commit = (text: string | null) => {
    if (text === null) return
    setDraft(null)
    const result = check(text)
    if (result.valid) onCommit(result.value)
  }

  return (
    <div className={`relative flex flex-col gap-0.5 ${className}`}>
      <label htmlFor={id} className="whitespace-nowrap text-[11px] text-muted-foreground">
        {label}
        {unit ? ` (${unit})` : ''}
      </label>
      <Input
        id={id}
        type="number"
        inputMode="decimal"
        min={low}
        max={high}
        step={step}
        disabled={disabled}
        value={draft ?? shown}
        onChange={(event) => {
          if (isStepEvent(event)) commit(event.target.value)
          else {
            setDraft(event.target.value)
            check(event.target.value)
          }
        }}
        onBlur={() => commit(draft)}
        onKeyDown={(event) => {
          if (event.key === 'Enter') commit(draft)
        }}
        className="h-[30px] px-2.5 text-[12.5px] tabular-nums"
      />
      {/* Laid into the row's padding, so a note moves nothing. */}
      <p
        role="status"
        className="absolute left-0 top-full whitespace-nowrap text-[10.5px] leading-[13px] text-[var(--nf-color-feedback-warning)]"
      >
        {clampNote ?? ''}
      </p>
      {note && (
        <p className="nf-meta absolute left-0 top-full whitespace-nowrap leading-[13px]">{note}</p>
      )}
    </div>
  )
}
