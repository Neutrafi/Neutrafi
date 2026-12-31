import { useState } from 'react'
import type { Change, Control, MixerState } from '@/lib/mixerApi'
import { FADER_STEPS, faderDb, faderPosition, levelText, OFF_DB } from '@/lib/mixerModel'
import { setDeviceVolume, type AudioDevice } from '@/lib/outputsApi'
import { useThrottled } from './useThrottled'
import { cn, messageOf } from '@/lib/utils'
import { LevelField, LevelSlider } from './LevelSlider'
import { SupportWord } from './SupportWord'

/** The volume of one output of the unit, the same as on its row under Devices. */
function OutputLevel({
  device,
  support,
  onNotice,
  onSettled,
}: {
  device: AudioDevice
  support: MixerState['outputs'][number]['support']
  onNotice: (message: string) => void
  onSettled: () => Promise<unknown>
}) {
  const [draft, setDraft] = useState<number | null>(null)
  const send = useThrottled<number>(async (_, percent) => {
    await setDeviceVolume(device.id, percent).catch((error) => onNotice(messageOf(error)))
  })
  const reported =
    device.volumeLevel == null
      ? null
      : Math.round(Math.max(0, Math.min(1, device.volumeLevel)) * 100)
  const percent = draft ?? reported
  const writable = device.volumeWritable ?? device.volume === 'hardware'
  const set = (next: number) => {
    const value = Math.max(0, Math.min(100, Math.round(next)))
    setDraft(value)
    send(device.id, value)
  }
  const release = () => {
    void send
      .flush()
      .then(onSettled)
      .finally(() => setDraft(null))
  }
  return (
    <div>
      <div className="flex items-baseline justify-between gap-2 text-[12px]">
        <span>{device.name}</span>
        <span className="flex items-baseline gap-2">
          <span className="font-semibold tabular-nums">
            {percent === null ? '?' : `${percent}%`}
          </span>
          <SupportWord support={support} />
        </span>
      </div>
      <div className="mt-1.5 flex h-5 items-center">
        <LevelSlider
          label={`${device.name} level`}
          position={percent}
          steps={100}
          step={1}
          bigStep={10}
          text={percent === null ? 'Unknown' : `${percent} percent`}
          disabled={!writable}
          onPosition={set}
          onStep={(by) => set((percent ?? 0) + by)}
          onRelease={release}
        />
      </div>
      {device.volumeReason && <p className="nf-meta mt-1 leading-4">{device.volumeReason}</p>}
    </div>
  )
}

function ControlLevel({
  control,
  onChange,
}: {
  control: Control & { kind: 'level' }
  onChange: (change: Change) => void
}) {
  const { id, name, db, max } = control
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
            position={db === null ? null : faderPosition(db, max)}
            steps={FADER_STEPS}
            step={1}
            bigStep={6}
            text={levelText(db)}
            onPosition={(position) => set(faderDb(position, max))}
            onStep={(by) => set(Math.max(OFF_DB, Math.min(max, (db ?? 0) + by)))}
          />
        </div>
        <LevelField label={`${name} in dB`} db={db} max={max} onCommit={set} />
        <span className="nf-meta">dB</span>
      </div>
    </div>
  )
}

export function Monitor({
  state,
  devices,
  onChange,
  onNotice,
  onSettled,
}: {
  state: MixerState
  devices: AudioDevice[]
  onChange: (change: Change) => void
  onNotice: (message: string) => void
  onSettled: () => Promise<unknown>
}) {
  const monitor = state.controls.filter((control) => control.source === null)
  const switches = monitor.filter((control) => control.kind === 'switch')
  const levels = monitor.filter((control) => control.kind === 'level')
  const choices = monitor.filter((control) => control.kind === 'choice')
  const outputs = state.outputs.flatMap(({ id, support }) => {
    const device = devices.find((entry) => entry.id === id)
    return device ? [{ device, support }] : []
  })

  return (
    <section
      className="nf-card flex min-w-[240px] flex-1 flex-col gap-4 p-4"
      aria-labelledby="mixer-monitor-title"
    >
      <h2 id="mixer-monitor-title" className="text-[13px] font-semibold">
        Monitor
      </h2>
      {outputs.map(({ device, support }) => (
        <OutputLevel
          key={device.id}
          device={device}
          support={support}
          onNotice={onNotice}
          onSettled={onSettled}
        />
      ))}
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
                'flex flex-col items-center gap-0.5',
                control.name.length > 10 && 'col-span-3',
              )}
            >
              <button
                type="button"
                aria-label={control.on === null ? `${control.name}, unknown` : control.name}
                aria-pressed={control.on === true}
                onClick={() => onChange({ type: 'switch', control: control.id, on: !control.on })}
                className={cn(
                  'nf-control min-h-8 w-full rounded-lg px-1 py-1 text-[12px] font-medium leading-4',
                  control.on === true && 'nf-accent-fill',
                  control.on === null &&
                    'border border-dashed border-[var(--nf-color-text-tertiary)]',
                )}
              >
                {control.name}
                {control.on === null && ' ?'}
              </button>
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
          <select
            className="nf-select"
            aria-label={control.name}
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
        </label>
      ))}
    </section>
  )
}
