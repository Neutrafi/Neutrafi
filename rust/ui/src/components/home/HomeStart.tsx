import { AppWindow, Smartphone, Speaker, X } from 'lucide-react'
import { useMemo, type ReactNode } from 'react'
import { MiniCurve } from '@/components/home/MiniCurve'
import { Button } from '@/components/ui/button'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { useOutputView } from '@/hooks/useOutputView'
import { approximateResponse, defaultBand, defaultSettings, responseFrequencies } from '@/lib/eq'
import { ROOM_MEASUREMENT_UNAVAILABLE } from '@/lib/measureApi'
import { calibrateActionPath, HEADPHONES_PATH, navigateTo } from '@/onboarding/navigation'
import { updateOnboarding } from '@/onboarding/onboardingStore'
import type { GlobalEq } from '@/types'

/** An example room for the picture: peaks and dips as Hz, dB. */
const ROOM = [
  [52, 9],
  [95, -4],
  [140, 6],
  [330, -5],
  [620, 3],
  [1900, -3],
  [3400, 4],
  [6200, -4],
  [11000, 3],
]
/** Example faders for the picture, from 0 to 100. */
const FADERS = [29, 32, 39, 42, 50, 61, 78, 82, 68, 65]

function Before(): ReactNode {
  const [before, after] = useMemo(() => {
    const room: GlobalEq = {
      ...defaultSettings(),
      parametric: {
        enabled: true,
        bands: ROOM.map(([frequencyHz, gainDb]) => ({
          ...defaultBand(),
          frequencyHz,
          gainDb,
          q: 2.5,
        })),
      },
    }
    const points = responseFrequencies(120).map((hz) => ({
      hz,
      db: approximateResponse(room, hz),
    }))
    return [points, points.map(({ hz, db }) => ({ hz, db: db * 0.1 }))]
  }, [])
  return (
    <>
      <div className="flex justify-between px-3.5 pt-3 text-[11px] font-semibold leading-4">
        <span className="text-[var(--nf-color-text-tertiary)]">Before</span>
        <span>After</span>
      </div>
      <MiniCurve
        lines={[{ points: before, dashed: true }, { points: after }]}
        className="min-h-0 w-full flex-1 py-2"
      />
    </>
  )
}

function Faders() {
  return (
    <div className="grid min-h-0 flex-1 grid-cols-10 px-3 py-6">
      {FADERS.map((level, index) => (
        <span key={index} className="relative mx-auto w-1 rounded-full bg-[var(--nf-glass-track)]">
          <span
            className="absolute inset-x-0 bottom-0 rounded-full bg-[var(--accent)]"
            style={{ height: `${level}%` }}
          />
          <span
            className="absolute left-1/2 h-4 w-4 -translate-x-1/2 translate-y-1/2 rounded-full bg-[linear-gradient(180deg,#fff,#eee)] shadow-[0_2px_5px_rgba(0,0,0,0.3),0_0_0_1px_rgba(0,0,0,0.12)]"
            style={{ bottom: `${level}%` }}
          />
        </span>
      ))}
    </div>
  )
}

function Door({
  title,
  text,
  picture,
  children,
}: {
  title: string
  text: string
  picture: ReactNode
  children: ReactNode
}) {
  return (
    <section
      aria-label={title}
      className="flex min-w-0 flex-col rounded-[20px] border border-[color-mix(in_srgb,var(--nf-glass-rim)_70%,transparent)] bg-[color-mix(in_srgb,var(--nf-color-text-primary)_5%,transparent)] p-3 shadow-[inset_0_1px_0_var(--nf-glass-spec),var(--nf-shadow-1)]"
    >
      <div
        className="flex min-h-[120px] flex-[1_1_0] flex-col overflow-hidden rounded-[14px] border border-[var(--nf-color-border-subtle)] bg-[color-mix(in_srgb,var(--nf-color-text-primary)_2.5%,transparent)]"
        aria-hidden="true"
      >
        {picture}
      </div>
      <div className="flex flex-col px-2 pb-2 pt-4">
        <h3 className="text-[17px] font-semibold leading-6 tracking-[-0.01em]">{title}</h3>
        <p className="mt-1 min-h-[57px] text-[13px] leading-[19px] text-[var(--nf-color-text-secondary)]">
          {text}
        </p>
        <div className="mt-4 flex flex-wrap gap-2">{children}</div>
      </div>
    </section>
  )
}

function Extra({
  icon,
  title,
  text,
  action,
  onAction,
}: {
  icon: ReactNode
  title: string
  text: string
  action: string
  onAction: () => void
}) {
  return (
    <li className="min-w-0 [&+&]:border-l [&+&]:border-[var(--nf-color-border-subtle)] [&+&]:pl-4">
      <p className="flex items-center gap-2 text-[13px] font-semibold leading-4">
        <span className="text-[var(--nf-color-text-secondary)]">{icon}</span>
        {title}
      </p>
      <p className="mt-1.5 truncate text-[12px] leading-4 text-[var(--nf-color-text-secondary)]">
        {text}
      </p>
      <Button
        size="sm"
        variant="secondary"
        className="mt-2.5"
        aria-label={`${action}: ${title}`}
        onClick={onAction}
      >
        {action}
      </Button>
    </li>
  )
}

/**
 * Home while nothing is set up: two equal ways in, correct or shape (47 · first
 * start). It goes when there is a correction or an EQ, or when it is dismissed.
 */
export function HomeStart({ onImportEq }: { onImportEq: () => void }) {
  const canMeasure = useHostPermissions()?.roomMeasurement !== false
  const { shown } = useOutputView()
  return (
    <div className="flex flex-1 flex-col gap-4" data-testid="home-start">
      <section
        className="nf-card nf-home-card flex flex-1 flex-col p-5"
        aria-labelledby="home-start-title"
      >
        <div className="flex items-start justify-between gap-3">
          <div>
            <h2
              id="home-start-title"
              className="text-[22px] font-semibold leading-7 tracking-[-0.015em]"
            >
              Where do you want to start?
            </h2>
            <p className="mt-1 text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
              Do one now and the other whenever you like. They play together.
            </p>
          </div>
          <button
            type="button"
            aria-label="Dismiss"
            title="Dismiss"
            onClick={() => updateOnboarding({ checklistDismissed: true })}
            className="-mr-1 inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-[var(--nf-color-text-tertiary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)] hover:text-foreground"
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
        <div className="nf-home-halves mt-4 flex-1 gap-3.5">
          <Door
            title="Correct your room or headphones"
            text={
              canMeasure
                ? 'Measure the room with your phone or a microphone, or import a file for your headphones.'
                : `Import a file for your headphones. ${ROOM_MEASUREMENT_UNAVAILABLE}`
            }
            picture={<Before />}
          >
            <Button
              disabled={!canMeasure}
              onClick={() => navigateTo('calibrate', undefined, calibrateActionPath(null))}
            >
              Measure
            </Button>
            <Button
              variant="secondary"
              aria-label="Import a headphone file"
              onClick={() => navigateTo('calibrate', undefined, HEADPHONES_PATH)}
            >
              Import…
            </Button>
          </Door>
          <Door
            title="Shape the sound with EQ"
            text="Move ten faders, set parametric bands, or bring a curve from Equalizer APO, REW or AutoEQ."
            picture={<Faders />}
          >
            <Button onClick={() => navigateTo('sound')}>Open EQ</Button>
            <Button variant="secondary" aria-label="Import an EQ" onClick={onImportEq}>
              Import…
            </Button>
          </Door>
        </div>
      </section>
      <section className="nf-card px-5 py-4" aria-label="Also useful">
        <ul className="grid grid-cols-3 gap-4">
          <Extra
            icon={<Speaker className="h-4 w-4" aria-hidden="true" />}
            title="Output"
            text={shown?.name ?? 'No output'}
            action="Change"
            onAction={() => navigateTo('outputs')}
          />
          <Extra
            icon={<Smartphone className="h-4 w-4" aria-hidden="true" />}
            title="Phone"
            text="Microphone and remote"
            action="Pair"
            onAction={() => navigateTo('settings', 'remote')}
          />
          <Extra
            icon={<AppWindow className="h-4 w-4" aria-hidden="true" />}
            title="Plugin"
            text="The same correction in a DAW"
            action="Set up"
            onAction={() => navigateTo('settings', 'plugin')}
          />
        </ul>
      </section>
    </div>
  )
}
