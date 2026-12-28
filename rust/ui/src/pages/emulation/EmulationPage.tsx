import { useCallback, useEffect, useRef, useState } from 'react'
import { useCorrectionOnlyBypass } from '@/hooks/useCorrection'
import { useEmulation } from '@/hooks/useEmulation'
import { useNotHeard } from '@/hooks/useNotHeard'
import { ApiError } from '@/lib/api'
import {
  DEFAULT_MARKS,
  IDLE_CONTROLS,
  USER_FILE_DEVICE_ID,
  emulationSettings,
  emulationSummary,
  stepDevice,
  toggleTranslationDevice,
  type EmulationControls,
} from '@/lib/emulation'
import { messageOf } from '@/lib/utils'
import type { CorrectionSnapshot } from '@/types'
import { DeviceList } from './DeviceList'
import { MixControls } from './MixControls'
import { NotePanel } from './NotePanel'
import { NowPlaying } from './NowPlaying'
import { StatusBar } from './StatusBar'

function errorText(cause: unknown): string {
  if (cause instanceof ApiError && cause.line !== undefined) {
    return `Line ${cause.line}: ${cause.message}`
  }
  return messageOf(cause)
}

/** Keys that move inside a control keep their meaning there. */
const ARROW_OWNERS =
  'input, textarea, select, [contenteditable="true"], [role="slider"], [role="tab"], [role="menu"], [role="dialog"]'

/**
 * The Emulation tab: one page of temporary listening controls. Nothing here is
 * saved in a profile, and everything ends when the tab is left.
 */
export function EmulationPage({ correction }: { correction: CorrectionSnapshot | null }) {
  useCorrectionOnlyBypass()
  const { set, clear, active, matchDb } = useEmulation()
  const notHeard = useNotHeard('the emulation is not heard')
  const disabled = notHeard !== null

  const [controls, setControls] = useState(IDLE_CONTROLS)
  const [marks, setMarks] = useState<readonly string[]>(DEFAULT_MARKS)
  const [message, setMessage] = useState<string | null>(null)
  // What the page shows, read before React renders it, so fast clicks build on each other.
  const latest = useRef(IDLE_CONTROLS)
  /** The last controls the stage took; a refused change goes back to them. */
  const taken = useRef(IDLE_CONTROLS)
  const requests = useRef(0)

  const show = useCallback((next: EmulationControls) => {
    latest.current = next
    setControls(next)
  }, [])

  const change = useCallback(
    (patch: Partial<EmulationControls>) => {
      const next = { ...latest.current, ...patch }
      const request = ++requests.current
      show(next)
      setMessage(null)
      set(emulationSettings(next)).then(
        () => {
          taken.current = next
        },
        (cause: unknown) => {
          if (request !== requests.current) return
          show(taken.current)
          setMessage(errorText(cause))
        },
      )
    },
    [set, show],
  )

  const play = useCallback(
    (device: string | null) => {
      const { levelDb, device: before } = latest.current
      change({ device, levelDb: device === before ? levelDb : 0 })
    },
    [change],
  )

  const step = useCallback(
    (direction: 1 | -1) => {
      const next = stepDevice(marks, latest.current.device, direction)
      if (next !== null) play(next)
    },
    [marks, play],
  )

  const mark = (device: string) => {
    const result = toggleTranslationDevice(marks, device)
    setMarks(result.selection)
    setMessage(result.message)
  }

  const chooseFile = async (chosen: File) => {
    const file = { name: chosen.name, text: await chosen.text() }
    change({ file, device: USER_FILE_DEVICE_ID, levelDb: 0 })
  }

  // Everything ends when the tab is left.
  useEffect(() => () => void clear(), [clear])

  // The stage is the source of truth: when the emulation ends elsewhere (the
  // output changed, the window closed, audio stopped), the page follows.
  const wasActive = useRef(active)
  useEffect(() => {
    const ended = wasActive.current && !active
    wasActive.current = active
    if (!ended || emulationSummary(emulationSettings(latest.current)) === null) return
    const { file, referenceDb } = latest.current
    requests.current += 1
    taken.current = { ...IDLE_CONTROLS, file, referenceDb }
    show(taken.current)
  }, [active, show])

  useEffect(() => {
    if (disabled) return
    const onKeyDown = (event: KeyboardEvent) => {
      const direction = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : null
      if (direction === null || event.altKey || event.ctrlKey || event.metaKey) return
      if (event.target instanceof Element && event.target.closest(ARROW_OWNERS)) return
      event.preventDefault()
      step(direction)
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [disabled, step])

  return (
    <div className="nf-page flex min-h-full flex-col gap-3 !pb-5 !pt-4">
      <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Emulation</h1>

      <div className="grid flex-1 gap-3 md:grid-cols-[17.5rem_minmax(0,1fr)] lg:grid-cols-[21.5rem_minmax(0,1fr)]">
        <DeviceList
          controls={controls}
          marks={marks}
          message={message}
          disabled={disabled}
          onPlay={play}
          onMark={mark}
          onFile={(file) => void chooseFile(file)}
          onStep={step}
        />
        <div className="flex min-w-0 flex-col gap-3">
          <NowPlaying
            controls={controls}
            correction={correction}
            matchDb={matchDb}
            disabled={disabled}
            onLevel={(levelDb) => change({ levelDb })}
          />
          <section
            aria-label="Mix and note"
            className="nf-card grid flex-1 gap-x-6 gap-y-4 px-6 py-4 md:grid-cols-[minmax(0,17rem)_minmax(0,1fr)]"
          >
            <MixControls controls={controls} disabled={disabled} onChange={change} />
            <div className="flex min-w-0 flex-col border-[var(--nf-ink-line)] md:border-l md:pl-6">
              <NotePanel controls={controls} />
            </div>
          </section>
        </div>
      </div>

      <StatusBar controls={controls} notHeard={notHeard} />
    </div>
  )
}
