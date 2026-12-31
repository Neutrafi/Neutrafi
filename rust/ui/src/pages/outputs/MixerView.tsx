import { CircleAlert, History } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import {
  applyMixer,
  getMixer,
  restoreMixer,
  type Change,
  type MixerState,
  type MixerUnit,
} from '@/lib/mixerApi'
import { applyChange, changeKey } from '@/lib/mixerModel'
import { subscribeDeviceChanges, type AudioDevice } from '@/lib/outputsApi'
import { messageOf } from '@/lib/utils'
import { Monitor } from './mixer/Monitor'
import { Strips } from './mixer/Strips'
import { SupportWord } from './mixer/SupportWord'
import { useThrottled } from './mixer/useThrottled'

export function MixerView({
  unit,
  devices,
  onNotice,
  onReload,
}: {
  unit: MixerUnit
  devices: AudioDevice[]
  onNotice: (message: string) => void
  onReload: () => Promise<unknown>
}) {
  const [state, setState] = useState<MixerState | null>(null)
  // What was moved and has not arrived yet, so a late answer cannot pull it back.
  const [drafts, setDrafts] = useState<ReadonlyMap<string, Change>>(new Map())
  const [mix, setMix] = useState(0)

  const load = useCallback(async () => {
    try {
      setState(await getMixer(unit.id))
    } catch (error) {
      onNotice(messageOf(error))
    }
  }, [unit.id, onNotice])

  // Read on opening, when a device changes and when the window comes back: a
  // button on the unit may have been pressed meanwhile.
  useEffect(() => {
    let cancelled = false
    let unlisten: () => void = () => {}
    const handle = window.setTimeout(() => void load(), 0)
    const focused = () => void load()
    window.addEventListener('focus', focused)
    void subscribeDeviceChanges(focused).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      window.clearTimeout(handle)
      window.removeEventListener('focus', focused)
      unlisten()
    }
  }, [load])

  const send = useThrottled<Change>(async (key, change) => {
    try {
      setState(await applyMixer(unit.id, change))
      // The unit links some switches: talkback dims, polarity sets mono.
      if (change.type === 'switch') await load()
    } catch (error) {
      onNotice(messageOf(error))
      await load()
    }
    setDrafts((current) => {
      if (current.get(key) !== change) return current
      const next = new Map(current)
      next.delete(key)
      return next
    })
  })

  const change = (next: Change) => {
    const key = changeKey(next)
    setDrafts((current) => new Map(current).set(key, next))
    send(key, next)
  }

  if (!state) {
    return (
      <p className="nf-meta mt-5" role="status">
        Reading the mixer of {unit.name}
      </p>
    )
  }
  const shown = [...drafts.values()].reduce(applyChange, state)

  return (
    <div className="mt-5">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2 px-1">
        <h2 className="text-[15px] font-semibold">{shown.name}</h2>
        <div className="nf-segmented nf-segmented-md" role="group" aria-label="Mix">
          {shown.mixes.map((entry, index) => (
            <button
              key={entry.name}
              type="button"
              className="nf-segment"
              aria-pressed={mix === index}
              onClick={() => setMix(index)}
            >
              {entry.name}
            </button>
          ))}
        </div>
        <SupportWord support={shown.stripSupport} />
        <Button
          type="button"
          variant="secondary"
          size="sm"
          className="ml-auto"
          disabled={!shown.canRestore}
          title={
            shown.canRestore
              ? 'Send the last mix Neutrafi set to the interface'
              : 'Neutrafi has not set anything in this mixer yet.'
          }
          onClick={() =>
            void restoreMixer(unit.id)
              .then((next) => {
                setState(next)
                onNotice('Neutrafi sent the last mix to the interface.')
              })
              .catch((error) => onNotice(messageOf(error)))
          }
        >
          <History className="h-3.5 w-3.5" aria-hidden="true" />
          Restore last mix
        </Button>
      </div>

      {shown.notice && (
        <div role="alert" className="nf-note mt-3 items-center" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          <span className="flex-1 text-[var(--nf-color-text-primary)]">{shown.notice}</span>
          <Button type="button" variant="secondary" size="sm" onClick={() => void load()}>
            Retry
          </Button>
        </div>
      )}

      <div className="mt-3 flex flex-wrap items-stretch gap-3">
        <section className="nf-card min-w-0 flex-[3_1_480px] p-4" aria-label="Sources">
          <Strips state={shown} mix={mix} onChange={change} />
        </section>
        <Monitor
          state={shown}
          devices={devices}
          onChange={change}
          onNotice={onNotice}
          onSettled={onReload}
        />
      </div>

      <p className="nf-meta mt-3 max-w-[90ch] px-1 leading-4">
        A question mark means unknown: the interface does not report this value. What you set stays
        shown until you unplug it. Neutrafi writes only what you move. A source that you set for the
        first time plays in the middle.
      </p>
    </div>
  )
}
