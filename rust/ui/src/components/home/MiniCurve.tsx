import { cn } from '@/lib/utils'
import type { ResponsePoint } from '@/types'

/** A curve without axes: a picture of what a layer does, not a chart to read. */
export function MiniCurve({
  lines,
  className,
}: {
  lines: ReadonlyArray<{ points: ResponsePoint[]; dashed?: boolean }>
  className?: string
}) {
  // Every curve fits, and a small one still looks small.
  const range = Math.max(
    8,
    ...lines.flatMap(({ points }) => points.map((point) => Math.abs(point.db))),
  )
  return (
    // The box sets the size: a square viewBox would ask for its own height.
    <div className={cn('relative', className)}>
      <svg
        viewBox="0 0 100 100"
        preserveAspectRatio="none"
        aria-hidden="true"
        className="absolute inset-0 h-full w-full overflow-visible"
      >
        <line
          x1="0"
          x2="100"
          y1="50"
          y2="50"
          stroke="var(--nf-color-chart-axis-line)"
          vectorEffect="non-scaling-stroke"
        />
        {lines.map(({ points, dashed }, index) => (
          <polyline
            key={index}
            points={points
              .map(
                ({ db }, at) =>
                  `${((at / (points.length - 1)) * 100).toFixed(2)},${(50 - (db / range) * 48).toFixed(2)}`,
              )
              .join(' ')}
            fill="none"
            stroke={
              dashed ? 'var(--nf-color-text-tertiary)' : 'var(--nf-color-chart-series-corrected)'
            }
            strokeWidth={dashed ? 1.5 : 2}
            strokeDasharray={dashed ? '3 4' : undefined}
            strokeLinejoin="round"
            strokeLinecap="round"
            vectorEffect="non-scaling-stroke"
          />
        ))}
      </svg>
    </div>
  )
}
