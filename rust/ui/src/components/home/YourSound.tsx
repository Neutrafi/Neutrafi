import { CircleAlert } from 'lucide-react'
import { useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { ResponseCurve } from '@/components/ResponseCurve'
import { GRAPH } from '@/lib/eqGraph'
import { isFlat, largestMove, type SoundCurves } from '@/lib/yourSound'
import { cn } from '@/lib/utils'
import type { ResponsePoint } from '@/types'

/** 28-liquid-glass card eyebrow: small, bold, accent-tinted (AA-safe focus shade). */
const EYEBROW = 'text-[11.5px] font-bold leading-[14px] tracking-[0.2px] text-[var(--accent-focus)]'

function signed(value: number): string {
  return `${value > 0 ? '+' : value < 0 ? '−' : ''}${Math.abs(value).toFixed(1)}`
}

function formatFrequency(hz: number): string {
  return hz < 1000 ? `${Math.round(hz)} Hz` : `${(hz / 1000).toFixed(hz < 10000 ? 1 : 0)} kHz`
}

/** Height of a flex-grown box, so the canvas fills whatever the card leaves it. */
function useBoxHeight<T extends HTMLElement>(fallback: number) {
  const ref = useRef<T>(null)
  const [height, setHeight] = useState(0)
  useLayoutEffect(() => {
    const element = ref.current
    if (!element || typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(([entry]) =>
      setHeight(Math.round(entry.contentRect.height)),
    )
    observer.observe(element)
    return () => observer.disconnect()
  }, [])
  return [ref, height || fallback] as const
}

function LegendRow({ line, children }: { line: ReactNode; children: ReactNode }) {
  return (
    <li className="flex items-center gap-2">
      {line}
      {children}
    </li>
  )
}

/**
 * The first card of Home: one curve for what you hear, and under it the two
 * things that shape it, Correction and EQ, side by side and equal (47.5 · mix 2).
 */
export function YourSound({
  name,
  detail,
  correctionLabel,
  curves,
  notApplied,
  error,
  children,
}: {
  name: string
  detail: string
  /** What the thin solid line is: the correction, or a target without one. */
  correctionLabel: string
  curves: SoundCurves
  /** Why the curve is not in the sound now. */
  notApplied?: string
  error?: string | null
  /** The two halves. */
  children: ReactNode
}) {
  const [chartBox, chartHeight] = useBoxHeight<HTMLDivElement>(220)
  const marker = notApplied ? null : largestMove(curves.sum)
  // One layer alone is what you hear; its own line would only hide under the sum.
  const both = !isFlat(curves.correction) && !isFlat(curves.eq)

  return (
    <section
      className="nf-card nf-home-card flex flex-1 flex-col p-5"
      aria-labelledby="home-sound-title"
    >
      <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2">
        <div className="min-w-0">
          <p className={EYEBROW}>Your sound</p>
          <h2
            id="home-sound-title"
            className="mt-1 text-[20px] font-semibold leading-6 tracking-[-0.01em] [overflow-wrap:anywhere]"
          >
            {name}
          </h2>
          <p className="mt-1 text-[12.5px] leading-4 text-[var(--nf-color-text-secondary)]">
            {detail}
          </p>
        </div>
        <ul className="mt-1.5 flex items-center gap-[18px] text-[12px] leading-4 text-[var(--nf-color-text-secondary)]">
          {both && (
            <>
              <LegendRow
                line={
                  <span
                    className="h-[1.5px] w-[18px] bg-[var(--nf-color-chart-series-measured)]"
                    aria-hidden="true"
                  />
                }
              >
                {correctionLabel}
              </LegendRow>
              <LegendRow
                line={
                  <span
                    className="w-[18px] border-t-2 border-dotted border-[var(--nf-color-chart-series-right)]"
                    aria-hidden="true"
                  />
                }
              >
                EQ
              </LegendRow>
            </>
          )}
          <LegendRow
            line={
              <span
                className="h-[3px] w-[18px] rounded-full bg-[var(--nf-color-chart-series-corrected)] shadow-[0_0_6px_var(--nf-glow)]"
                aria-hidden="true"
              />
            }
          >
            What you hear
          </LegendRow>
        </ul>
      </div>

      {error && (
        <p role="alert" className="nf-note mt-3" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          {error}
        </p>
      )}

      <div ref={chartBox} className="relative -mr-3 ml-1 mt-3 min-h-[170px] flex-[25_1_0]">
        <div className="absolute inset-0">
          <ResponseCurve
            response={curves.sum}
            measured={both ? curves.correction : undefined}
            compare={both ? curves.eq : undefined}
            height={chartHeight}
            overlay={notApplied}
            showNodes={false}
            ariaLabel="What you hear: the filters that are applied, not a room measurement"
          >
            {marker && <CurveMarker point={marker} />}
          </ResponseCurve>
        </div>
      </div>

      <div className="nf-home-halves mt-3 flex-[30_1_0] gap-3">{children}</div>
    </section>
  )
}

/** Inspect marker on the largest move of the curve (design 28 drawGraphCard). */
function CurveMarker({ point }: { point: ResponsePoint }) {
  const { pad, fMin, fMax, dbMin, dbMax } = GRAPH
  const fx = Math.log10(point.hz / fMin) / Math.log10(fMax / fMin)
  const fy = (dbMax - Math.min(dbMax, Math.max(dbMin, point.db))) / (dbMax - dbMin)
  // On the open side of the curve: above a boost and below a cut, inside the plot.
  const pillAbove = fy > (point.db > 0 ? 0.27 : 0.73)
  const left = `calc(${pad.left}px + ${fx} * (100% - ${pad.left + pad.right}px))`
  const top = `calc(${pad.top}px + ${fy} * (100% - ${pad.top + pad.bottom}px))`
  return (
    <div className="pointer-events-none absolute inset-0" data-testid="curve-marker">
      <span
        className="absolute w-px bg-[var(--accent)] opacity-40"
        style={{ left, top: pad.top, bottom: pad.bottom }}
      />
      <span
        className="absolute h-3.5 w-3.5 -translate-x-1/2 -translate-y-1/2 rounded-full border-[2.5px] border-white bg-[var(--accent)] shadow-[0_0_12px_var(--nf-glow),0_1px_2px_rgba(0,0,0,0.3)]"
        style={{ left, top }}
      />
      <span
        className={cn(
          'absolute flex items-baseline gap-2 whitespace-nowrap rounded-[12px] border border-[var(--nf-glass-rim)] bg-[var(--nf-color-surface-overlay)] px-3 py-[7px] shadow-[inset_0_1px_0_var(--nf-glass-spec),var(--nf-shadow-card)] backdrop-blur-[20px]',
          // Keep the pill inside the plot: flip left near 20 kHz.
          fx > 0.62 ? '-translate-x-[calc(100%+16px)]' : 'translate-x-4',
          pillAbove ? '-translate-y-[calc(100%+12px)]' : 'translate-y-3',
        )}
        style={{ left, top }}
      >
        <span className="text-[12.5px] font-semibold tabular-nums">
          {formatFrequency(point.hz)}
        </span>
        <span className="text-[12.5px] font-semibold tabular-nums text-[var(--accent-focus)]">
          {signed(point.db)} dB
        </span>
        <span className="text-[12px] text-[var(--nf-color-text-secondary)]">
          {point.db < 0 ? 'largest cut' : 'largest boost'}
        </span>
      </span>
    </div>
  )
}
