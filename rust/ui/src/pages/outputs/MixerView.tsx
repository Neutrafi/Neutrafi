import { CircleAlert, History } from 'lucide-react'
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import {
  applyMixer,
  getMixer,
  restoreMixer,
  waitMixer,
  type Change,
  type MixerState,
  type MixerUnit,
} from '@/lib/mixerApi'
import { applyChange, changeKey } from '@/lib/mixerModel'
import { subscribeDeviceChanges, type AudioDevice } from '@/lib/outputsApi'
import { messageOf } from '@/lib/utils'
import { Groups } from './mixer/Groups'
import { Monitor } from './mixer/Monitor'
import { Strips } from './mixer/Strips'
import { SupportWord } from './mixer/SupportWord'
import { useThrottled } from './mixer/useThrottled'

/** More mixes than this go in a list: a row of buttons would wrap. */
const MOST_SEGMENTS = 6
/** The pause after a wait that failed, before the next one. */
const WAIT_AGAIN_MS = 5000
/** How often a read that waits for a move to end looks again. */
const SETTLE_MS = 200

const sleep = (ms: number) => new Promise((resolve) => window.setTimeout(resolve, ms))

/** Why the unit cannot be read, and the way to try again. */
function Problem({ message, onRetry }: { message: string; onRetry: () => void }) {
  return (
    <div role="alert" className="nf-note mt-3 items-center" data-tone="danger">
      <CircleAlert aria-hidden="true" />
      <span className="flex-1 text-[var(--nf-color-text-primary)]">{message}</span>
      <Button type="button" variant="secondary" size="sm" onClick={onRetry}>
        Retry
      </Button>
    </div>
  )
}

export function MixerView({
  unit,
  units,
  onUnit,
  devices,
  onNotice,
  onReload,
}: {
  unit: MixerUnit
  /** Every connected interface with a mixer. */
  units: MixerUnit[]
  onUnit: (id: string) => void
  devices: AudioDevice[]
  onNotice: (message: string) => void
  onReload: () => Promise<unknown>
}) {
  const [state, setState] = useState<MixerState | null>(null)
  // What was moved and has not arrived yet, so a late answer cannot pull it back.
  const [drafts, setDrafts] = useState<ReadonlyMap<string, Change>>(new Map())
  const [mix, setMix] = useState(0)
  // Why the last read failed.
  const [failed, setFailed] = useState<string | null>(null)
  const moving = useRef(false)
  useLayoutEffect(() => {
    moving.current = drafts.size > 0
  }, [drafts])

  const load = useCallback(async () => {
    try {
      setState(await getMixer(unit.id))
      setFailed(null)
    } catch (error) {
      setFailed(messageOf(error))
    }
  }, [unit.id])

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

  // What is turned on the unit itself shows up while the view is open.
  const live = state?.live ?? false
  useEffect(() => {
    if (!live) return
    let cancelled = false
    void (async () => {
      while (!cancelled) {
        if (document.hidden) {
          await sleep(1000)
          continue
        }
        try {
          const changed = await waitMixer(unit.id)
          // Reading holds the unit's port, so what is being moved would stall.
          while (changed && moving.current && !cancelled) await sleep(SETTLE_MS)
          if (changed && !cancelled) await load()
        } catch {
          await sleep(WAIT_AGAIN_MS)
        }
      }
    })()
    return () => {
      cancelled = true
    }
  }, [live, unit.id, load])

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

  const picker = units.length > 1 && (
    <select
      className="nf-select"
      aria-label="Interface"
      value={unit.id}
      onChange={(event) => onUnit(event.target.value)}
    >
      {units.map((entry) => (
        <option key={entry.id} value={entry.id}>
          {entry.name}
        </option>
      ))}
    </select>
  )
  if (!state) {
    return (
      <div className="mt-5">
        {picker}
        {failed ? (
          <Problem message={failed} onRetry={() => void load()} />
        ) : (
          <p className="nf-meta mt-3" role="status">
            Reading the mixer of {unit.name}
          </p>
        )}
      </div>
    )
  }
  const shown = [...drafts.values()].reduce(applyChange, state)
  // A unit that does not answer can list fewer mixes than a moment ago.
  const at = Math.min(mix, shown.mixes.length - 1)
  const cells = shown.sources.flatMap((source) => source.cells)

  return (
    <div className="mt-5">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2 px-1">
        <h2 className="text-[15px] font-semibold">{shown.name}</h2>
        {picker}
        {shown.mixes.length > MOST_SEGMENTS ? (
          <select
            className="nf-select"
            aria-label="Mix"
            value={at}
            onChange={(event) => setMix(Number(event.target.value))}
          >
            {shown.mixes.map((entry, index) => (
              <option key={entry.name} value={index}>
                {entry.name}
              </option>
            ))}
          </select>
        ) : (
          <div className="nf-segmented nf-segmented-md" role="group" aria-label="Mix">
            {shown.mixes.map((entry, index) => (
              <button
                key={entry.name}
                type="button"
                className="nf-segment"
                aria-pressed={at === index}
                onClick={() => setMix(index)}
              >
                {entry.name}
              </button>
            ))}
          </div>
        )}
        <SupportWord support={shown.stripSupport} />
        {shown.keepsMix ? (
          <span className="nf-meta ml-auto">The interface keeps its mix itself.</span>
        ) : (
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
        )}
      </div>

      {(failed ?? shown.notice) && (
        <Problem message={failed ?? shown.notice ?? ''} onRetry={() => void load()} />
      )}

      <div className="mt-3 flex flex-wrap items-stretch gap-3">
        {at >= 0 && (
          <section className="nf-card min-w-0 flex-[3_1_480px] p-4" aria-label="Sources">
            <Strips state={shown} mix={at} onChange={change} />
          </section>
        )}
        <Monitor
          state={shown}
          devices={devices}
          onChange={change}
          onNotice={onNotice}
          onSettled={onReload}
        />
      </div>

      <Groups controls={shown.controls} onChange={change} />

      <p className="nf-meta mt-3 max-w-[90ch] px-1 leading-4">
        A question mark means unknown: the interface does not report this value.
        {cells.some((cell) => cell.absent) && ' A dash means the interface has no such path.'} What
        you set stays shown until you unplug it. Neutrafi writes only what you move.
        {shown.sources.some((source) => source.pan) &&
          ' A source that you set for the first time plays in the middle.'}
      </p>
    </div>
  )
}
