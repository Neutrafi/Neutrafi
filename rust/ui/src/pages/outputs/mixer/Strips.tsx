import type { Cell, Change, MixerState, MixSource } from '@/lib/mixerApi'
import { FADER_STEPS, faderDb, faderPosition, levelText, OFF_DB, panText } from '@/lib/mixerModel'
import { ChoiceSelect, SwitchButton } from './Controls'
import { LevelField, LevelSlider } from './LevelSlider'
import { SupportWord } from './SupportWord'

const FIRST = 'Set the level first: the interface does not report it.'
const SMALL = 'min-w-7 rounded-md px-1.5 py-1 text-[11px]'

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

function Pan({
  source,
  name,
  cell,
  onPan,
}: {
  source: MixSource
  name: string
  cell: Cell
  onPan: (pan: number) => void
}) {
  const word = source.stereo ? 'balance' : 'pan'
  if (cell.pan === null) {
    return (
      <span className="nf-meta w-full text-center" title={FIRST}>
        <span aria-hidden="true">?</span>
        <span className="sr-only">
          {source.name} {word} unknown
        </span>
      </span>
    )
  }
  return (
    <input
      type="range"
      className="nf-range w-full"
      min={-100}
      max={100}
      step={5}
      value={Math.round((cell.pan - 0.5) * 200)}
      aria-label={`${name} ${word}`}
      aria-valuetext={panText(cell.pan)}
      title={panText(cell.pan)}
      onChange={(event) => onPan(Number(event.target.value) / 200 + 0.5)}
    />
  )
}

/** One strip for each source, with only what the interface has for it. */
export function Strips({
  state,
  mix,
  onChange,
}: {
  state: MixerState
  mix: number
  onChange: (change: Change) => void
}) {
  const bus = state.mixes[mix]
  // A path that does not exist has no level to bring back after a solo.
  const everyLevelKnown = state.sources.every(
    ({ cells }) => cells[mix].absent || cells[mix].levelDb !== null,
  )
  const inStrip = state.controls.filter((control) => control.source !== null)
  const anyPan = state.sources.some((source) => source.pan)
  // A list of sources needs room for names such as "Analogue 1".
  const width = inStrip.some((control) => control.kind === 'choice') ? 'w-[92px]' : 'w-[76px]'
  // Room for the fullest strip, so that the faders stay in one row.
  const rows = Math.max(
    0,
    ...state.sources.map((_, index) => inStrip.filter((c) => c.source === index).length),
  )

  return (
    <div className="flex items-stretch gap-1 overflow-x-auto pb-1">
      {state.sources.map((source, index) => {
        const cell = source.cells[mix]
        const name = `${source.name} in ${bus.name}`
        const unset = cell.levelDb === null
        return (
          <div
            key={source.name}
            role="group"
            aria-label={source.name}
            className={`flex ${width} shrink-0 flex-col items-center gap-2`}
          >
            <span className="flex h-8 items-end text-center text-[11.5px] font-medium leading-4">
              {/* A hyphen that does not break keeps "1-2" on one line. */}
              {source.name.replace('-', '\u2011')}
            </span>
            {rows > 0 && (
              <div
                className="flex w-full flex-col items-center justify-end gap-1"
                style={{ minHeight: rows * 26 }}
              >
                {inStrip
                  .filter((control) => control.source === index)
                  .map((control) =>
                    control.kind === 'switch' ? (
                      <SwitchButton
                        key={control.id}
                        label={`${source.name} ${control.name}`}
                        text={control.name}
                        on={control.on}
                        confirm={control.confirm}
                        title={`${source.name} ${control.name}`}
                        className={SMALL}
                        onToggle={(on) => onChange({ type: 'switch', control: control.id, on })}
                      />
                    ) : control.kind === 'choice' ? (
                      <ChoiceSelect
                        key={control.id}
                        control={control}
                        label={control.name}
                        className="!h-6 w-full !pl-1.5 !pr-4 !text-[11px] [background-position:right_4px_center,0_0]"
                        onChange={onChange}
                      />
                    ) : null,
                  )}
              </div>
            )}
            {cell.absent ? (
              <span className="nf-meta flex h-36 items-center" title="No path into this mix">
                <span aria-hidden="true">–</span>
                <span className="sr-only">
                  {source.name} has no path into {bus.name}
                </span>
              </span>
            ) : (
              <>
                {anyPan && (
                  <div className="flex h-5 w-full items-center px-1">
                    {source.pan && (
                      <Pan
                        source={source}
                        name={name}
                        cell={cell}
                        onPan={(pan) => onChange({ type: 'pan', source: index, mix, pan })}
                      />
                    )}
                  </div>
                )}
                <Fader
                  label={`${name} level`}
                  db={cell.levelDb}
                  max={state.sourceMaxDb}
                  onChange={(db) => onChange({ type: 'level', source: index, mix, db })}
                />
                <div className="flex gap-1">
                  {source.mute && (
                    <SwitchButton
                      label={`Mute ${name}`}
                      text="M"
                      on={cell.muted}
                      disabled={unset}
                      title={unset ? FIRST : 'Mute'}
                      className={SMALL}
                      onToggle={(on) => onChange({ type: 'mute', source: index, mix, on })}
                    />
                  )}
                  {source.solo && (
                    <SwitchButton
                      label={`Solo ${name}`}
                      text="S"
                      on={cell.soloed}
                      disabled={unset || !everyLevelKnown}
                      title={
                        everyLevelKnown
                          ? 'Solo'
                          : 'Solo needs every level of this mix, so that each can come back.'
                      }
                      className={SMALL}
                      onToggle={(on) => onChange({ type: 'solo', source: index, mix, on })}
                    />
                  )}
                </div>
              </>
            )}
          </div>
        )
      })}
      {bus.hasLevel && (
        <div
          role="group"
          aria-label="Mix level"
          className="ml-2 flex w-[76px] shrink-0 flex-col items-center justify-end gap-2 border-l border-[var(--nf-ink-line)] pl-2"
        >
          <span className="text-center text-[11.5px] font-semibold leading-4">Mix level</span>
          <SupportWord support={state.mixLevelSupport} />
          <Fader
            label={`${bus.name} mix level`}
            db={bus.levelDb}
            max={state.mixMaxDb}
            onChange={(db) => onChange({ type: 'mixLevel', mix, db })}
          />
          <span className="h-6" aria-hidden="true" />
        </div>
      )}
    </div>
  )
}
