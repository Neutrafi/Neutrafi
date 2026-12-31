import { useState } from 'react'
import type { Change, MixerState } from '@/lib/mixerApi'
import { setDeviceVolume, type AudioDevice } from '@/lib/outputsApi'
import { useThrottled } from './useThrottled'
import { messageOf } from '@/lib/utils'
import { ControlSet } from './Controls'
import { LevelSlider } from './LevelSlider'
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
  const monitor = state.controls.filter((control) => control.source === null && !control.group)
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
      <ControlSet controls={monitor} onChange={onChange} />
    </section>
  )
}
