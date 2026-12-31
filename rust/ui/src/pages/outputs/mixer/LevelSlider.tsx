import { useState, type KeyboardEvent } from 'react'
import { Input } from '@/components/ui/input'
import { Slider } from '@/components/ui/slider'
import { formatLevel, parseLevel } from '@/lib/mixerModel'

/** The hollow handle with a question mark of a value that nobody knows. */
const UNKNOWN_THUMB =
  'relative bg-none bg-[var(--nf-color-surface-base)] border border-dashed border-[var(--nf-color-text-secondary)] shadow-none after:absolute after:inset-0 after:flex after:items-center after:justify-center after:text-[11px] after:font-semibold after:text-[var(--nf-color-text-secondary)] after:content-["?"]'

/**
 * A slider that can hold an unknown value. From unknown no key takes a step:
 * only Home, to the quietest end. A click or a drag sets an exact place.
 */
export function LevelSlider({
  label,
  position,
  steps,
  step,
  bigStep,
  text,
  vertical = false,
  disabled = false,
  onPosition,
  onStep,
  onRelease,
}: {
  label: string
  /** 0 to `steps`, or null when the value is unknown. */
  position: number | null
  steps: number
  /** One arrow key and one page key, in the unit of the value. */
  step: number
  bigStep: number
  /** The value in words, or "Unknown". */
  text: string
  vertical?: boolean
  disabled?: boolean
  onPosition: (position: number) => void
  /** A key asked for a move by this much; infinities are the two ends. */
  onStep: (by: number) => void
  onRelease?: () => void
}) {
  const unknown = position === null
  const keys: Record<string, number> = {
    ArrowUp: step,
    ArrowRight: step,
    ArrowDown: -step,
    ArrowLeft: -step,
    PageUp: bigStep,
    PageDown: -bigStep,
    Home: -Infinity,
    End: Infinity,
  }
  const onKeyDown = (event: KeyboardEvent) => {
    const by = keys[event.key]
    if (by === undefined) return
    event.preventDefault()
    if (disabled || (unknown && by !== -Infinity)) return
    onStep(by)
  }
  return (
    <Slider
      orientation={vertical ? 'vertical' : 'horizontal'}
      min={0}
      max={steps}
      step={1}
      // Mid-travel, so the handle of an unknown value reads as neither end.
      value={[position ?? steps / 2]}
      disabled={disabled}
      onValueChange={([next]) => onPosition(next)}
      onValueCommit={onRelease}
      onKeyDown={onKeyDown}
      onKeyUp={onRelease}
      thumbLabel={label}
      thumbValueText={text}
      thumbClassName={unknown ? UNKNOWN_THUMB : undefined}
      className={unknown ? '[&>span:first-child>span]:hidden' : undefined}
    />
  )
}

/** Type an exact level. Empty with a question mark while it is unknown. */
export function LevelField({
  label,
  db,
  max,
  min,
  disabled = false,
  onCommit,
}: {
  label: string
  db: number | null
  max: number
  min?: number
  disabled?: boolean
  onCommit: (db: number) => void
}) {
  // No number input: its arrow keys and spin buttons would step from nothing.
  const [draft, setDraft] = useState<string | null>(null)
  const commit = () => {
    if (draft === null) return
    const next = parseLevel(draft, max, min)
    setDraft(null)
    if (next !== null && next !== db) onCommit(next)
  }
  return (
    <Input
      type="text"
      inputMode="decimal"
      aria-label={label}
      placeholder="?"
      title={db === null ? 'Unknown. Type a level in dB to set it.' : 'Level in dB'}
      disabled={disabled}
      value={draft ?? (db === null ? '' : formatLevel(db))}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={commit}
      onKeyDown={(event) => {
        if (event.key === 'Enter') commit()
      }}
      className="h-7 w-16 px-1 text-center text-[12px] tabular-nums"
    />
  )
}
