import type { Change, Control, MixerState } from '@/lib/mixerApi'
import { FADER_STEPS, faderDb, faderPosition, levelText, OFF_DB, panText } from '@/lib/mixerModel'
import { cn } from '@/lib/utils'
import { LevelField, LevelSlider } from './LevelSlider'
import { SupportWord } from './SupportWord'

/** A source goes into a mix at +6 dB at most; the mix itself at 0 dB. */
const SOURCE_MAX = 6
const MIX_MAX = 0

function Fader({
  label,
  db,
  max,
  onChange,
}: {
  label: string
  db: number | null
  max: number
  onChange: (db: number) => void
}) {
  return (
    <>
      <div className="flex h-36 justify-center">
        <LevelSlider
          vertical
          label={label}
          position={db === null ? null : faderPosition(db, max)}
          steps={FADER_STEPS}
          step={1}
          bigStep={6}
          text={levelText(db)}
          onPosition={(position) => onChange(faderDb(position, max))}
          onStep={(by) => onChange(Math.max(OFF_DB, Math.min(max, (db ?? 0) + by)))}
        />
      </div>
      <LevelField label={`${label} in dB`} db={db} max={max} onCommit={onChange} />
    </>
  )
}

function ToggleButton({
  label,
  text,
  on,
  disabled = false,
  title,
  onToggle,
}: {
  label: string
  text: string
  on: boolean | null
  disabled?: boolean
  title?: string
  onToggle: (on: boolean) => void
}) {
  return (
    <button
      type="button"
      aria-label={on === null ? `${label}, unknown` : label}
      aria-pressed={on === true}
      disabled={disabled}
      title={title}
      onClick={() => onToggle(!on)}
      className={cn(
        'nf-control min-w-7 rounded-md px-1.5 py-1 text-[11px] font-medium leading-4 disabled:opacity-45',
        on === true && 'nf-accent-fill',
        on === null && 'border border-dashed border-[var(--nf-color-text-tertiary)]',
      )}
    >
      {text}
    </button>
  )
}

export function Strips({
  state,
  mix,
  onChange,
}: {
  state: MixerState
  mix: number
  onChange: (change: Change) => void
}) {
  const mixName = state.mixes[mix].name
  const everyLevelKnown = state.sources.every((source) => source.cells[mix].levelDb !== null)
  const inputControls = (source: number) =>
    state.controls.filter(
      (control): control is Control & { kind: 'switch' } =>
        control.source === source && control.kind === 'switch',
    )
  const anyInputControls = state.controls.some((control) => control.source !== null)

  return (
    <div className="flex items-stretch gap-1 overflow-x-auto pb-1">
      {state.sources.map((source, index) => {
        const cell = source.cells[mix]
        const name = `${source.name} in ${mixName}`
        const unset = cell.levelDb === null
        const first = 'Set the level first: the interface does not report it.'
        return (
          <div
            key={source.name}
            role="group"
            aria-label={source.name}
            className="flex w-[76px] shrink-0 flex-col items-center gap-2"
          >
            <span className="flex h-8 items-end text-center text-[11.5px] font-medium leading-4">
              {/* A hyphen that does not break keeps "1-2" on one line. */}
              {source.name.replace('-', '\u2011')}
            </span>
            {anyInputControls && (
              <div className="flex h-[52px] flex-col items-center justify-end gap-1">
                {inputControls(index).map((control) => (
                  <ToggleButton
                    key={control.id}
                    label={`${source.name} ${control.name}`}
                    text={control.name}
                    on={control.on}
                    title={`${source.name} ${control.name}`}
                    onToggle={(on) => onChange({ type: 'switch', control: control.id, on })}
                  />
                ))}
              </div>
            )}
            <div className="flex h-5 w-full items-center px-1">
              {cell.pan === null ? (
                <span className="nf-meta w-full text-center" title={first}>
                  <span aria-hidden="true">?</span>
                  <span className="sr-only">
                    {source.name} {source.stereo ? 'balance' : 'pan'} unknown
                  </span>
                </span>
              ) : (
                <input
                  type="range"
                  className="nf-range w-full"
                  min={-100}
                  max={100}
                  step={5}
                  value={Math.round((cell.pan - 0.5) * 200)}
                  aria-label={`${name} ${source.stereo ? 'balance' : 'pan'}`}
                  aria-valuetext={panText(cell.pan)}
                  title={panText(cell.pan)}
                  onChange={(event) =>
                    onChange({
                      type: 'pan',
                      source: index,
                      mix,
                      pan: Number(event.target.value) / 200 + 0.5,
                    })
                  }
                />
              )}
            </div>
            <Fader
              label={`${name} level`}
              db={cell.levelDb}
              max={SOURCE_MAX}
              onChange={(db) => onChange({ type: 'level', source: index, mix, db })}
            />
            <div className="flex gap-1">
              <ToggleButton
                label={`Mute ${name}`}
                text="M"
                on={cell.muted}
                disabled={unset}
                title={unset ? first : 'Mute'}
                onToggle={(on) => onChange({ type: 'mute', source: index, mix, on })}
              />
              <ToggleButton
                label={`Solo ${name}`}
                text="S"
                on={cell.soloed}
                disabled={unset || !everyLevelKnown}
                title={
                  everyLevelKnown
                    ? 'Solo'
                    : 'Solo needs every level of this mix, so that each can come back.'
                }
                onToggle={(on) => onChange({ type: 'solo', source: index, mix, on })}
              />
            </div>
          </div>
        )
      })}
      <div
        role="group"
        aria-label="Mix level"
        className="ml-2 flex w-[76px] shrink-0 flex-col items-center justify-end gap-2 border-l border-[var(--nf-ink-line)] pl-2"
      >
        <span className="text-center text-[11.5px] font-semibold leading-4">Mix level</span>
        <SupportWord support={state.mixLevelSupport} />
        <Fader
          label={`${mixName} mix level`}
          db={state.mixes[mix].levelDb}
          max={MIX_MAX}
          onChange={(db) => onChange({ type: 'mixLevel', mix, db })}
        />
        <span className="h-6" aria-hidden="true" />
      </div>
    </div>
  )
}
