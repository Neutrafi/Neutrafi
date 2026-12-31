import { useEffect, useId, useState } from 'react'
import type { Change, Control } from '@/lib/mixerApi'
import { FADER_STEPS, faderDb, faderPosition, levelText } from '@/lib/mixerModel'
import { cn } from '@/lib/utils'
import { LevelField, LevelSlider } from './LevelSlider'
import { SupportWord } from './SupportWord'

/** How long a switch that asks twice waits for the second press. */
const ARMED_MS = 6000

/**
 * A button that shows on, off or unknown. With `confirm`, turning it on takes a
 * second press, and it says what that press does.
 */
export function SwitchButton({
  label,
  text,
  on,
  confirm = false,
  disabled = false,
  title,
  className,
  onToggle,
}: {
  label: string
  text: string
  on: boolean | null
  confirm?: boolean
  disabled?: boolean
  title?: string
  className: string
  onToggle: (on: boolean) => void
}) {
  const [armed, setArmed] = useState(false)
  const note = useId()
  const name = on === null ? `${label}, unknown` : label
  useEffect(() => {
    if (!armed) return
    const handle = window.setTimeout(() => setArmed(false), ARMED_MS)
    return () => window.clearTimeout(handle)
  }, [armed])
  return (
    <>
      <button
        type="button"
        // The name holds the words on the button, for voice control.
        aria-label={armed ? `Press again: ${name}` : name}
        aria-pressed={on === true}
        aria-describedby={armed ? note : undefined}
        disabled={disabled}
        title={title}
        onClick={(event) => {
          // Only turning it on can harm something.
          if (!confirm || on === true) return onToggle(!on)
          if (!armed) return setArmed(true)
          // The second half of a double click is not a second decision.
          if (event.detail > 1) return
          setArmed(false)
          onToggle(true)
        }}
        onKeyDown={(event) => {
          if (event.key === 'Escape') setArmed(false)
          // A held key is one press.
          if (confirm && event.repeat) event.preventDefault()
        }}
        onBlur={() => setArmed(false)}
        className={cn(
          'nf-control font-medium leading-4 disabled:opacity-45',
          on === true && 'nf-accent-fill',
          on === null && 'border border-dashed border-[var(--nf-color-text-tertiary)]',
          armed && 'border border-solid border-[var(--nf-color-feedback-danger)]',
          className,
        )}
      >
        {armed ? 'Press again' : text}
      </button>
      {confirm && (
        <span id={note} role="status" className={armed ? 'nf-meta leading-4' : 'sr-only'}>
          {armed && `48 V can damage some microphones. Press again to turn on ${label}.`}
        </span>
      )}
    </>
  )
}

/** A list of choices, with "Unknown" while the unit does not say which. */
export function ChoiceSelect({
  control,
  label,
  className,
  onChange,
}: {
  control: Control & { kind: 'choice' }
  label: string
  className?: string
  onChange: (change: Change) => void
}) {
  return (
    <select
      className={cn('nf-select', className)}
      aria-label={label}
      title={label}
      value={control.option ?? ''}
      onChange={(event) =>
        onChange({ type: 'choice', control: control.id, option: Number(event.target.value) })
      }
    >
      {control.option === null && (
        <option value="" disabled>
          Unknown
        </option>
      )}
      {control.options.map((option, index) => (
        <option key={option} value={index}>
          {option}
        </option>
      ))}
    </select>
  )
}

function ControlLevel({
  control,
  onChange,
}: {
  control: Control & { kind: 'level' }
  onChange: (change: Change) => void
}) {
  const { id, name, db, min, max } = control
  const set = (next: number) => onChange({ type: 'controlLevel', control: id, db: next })
  return (
    <div>
      <div className="flex items-baseline justify-between gap-2 text-[12px]">
        <span>{name}</span>
        <SupportWord support={control.support} />
      </div>
      <div className="mt-1 flex items-center gap-2">
        <div className="flex h-5 flex-1 items-center">
          <LevelSlider
            label={name}
            position={db === null ? null : faderPosition(db, max, min)}
            steps={FADER_STEPS}
            step={1}
            bigStep={6}
            text={levelText(db)}
            onPosition={(position) => set(faderDb(position, max, min))}
            onStep={(by) => set(Math.max(min, Math.min(max, (db ?? 0) + by)))}
          />
        </div>
        <LevelField label={`${name} in dB`} db={db} max={max} min={min} onCommit={set} />
        <span className="nf-meta">dB</span>
      </div>
    </div>
  )
}

/** Levels, then switches, then lists: one section of the mixer's controls. */
export function ControlSet({
  controls,
  onChange,
}: {
  controls: Control[]
  onChange: (change: Change) => void
}) {
  const levels = controls.filter((control) => control.kind === 'level')
  const switches = controls.filter((control) => control.kind === 'switch')
  const choices = controls.filter((control) => control.kind === 'choice')
  return (
    <>
      {levels.map((control) => (
        <ControlLevel key={control.id} control={control} onChange={onChange} />
      ))}
      {switches.length > 0 && (
        <div className="grid grid-cols-3 gap-2">
          {switches.map((control) => (
            <div
              key={control.id}
              // A long name takes the whole row, so it stays inside its button.
              className={cn(
                'flex flex-col items-center gap-0.5 text-center',
                control.name.length > 10 && 'col-span-3',
              )}
            >
              <SwitchButton
                label={control.name}
                text={control.on === null ? `${control.name} ?` : control.name}
                on={control.on}
                confirm={control.confirm}
                className="min-h-8 w-full rounded-lg px-1 py-1 text-[12px]"
                onToggle={(on) => onChange({ type: 'switch', control: control.id, on })}
              />
              <SupportWord support={control.support} />
            </div>
          ))}
        </div>
      )}
      {choices.map((control) => (
        <label key={control.id} className="flex flex-col gap-1.5 text-[12px]">
          <span className="flex items-baseline justify-between gap-2">
            {control.name}
            <SupportWord support={control.support} />
          </span>
          <ChoiceSelect control={control} label={control.name} onChange={onChange} />
        </label>
      ))}
    </>
  )
}
