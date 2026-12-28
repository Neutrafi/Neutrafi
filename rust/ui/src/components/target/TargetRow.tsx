import { CircleCheck } from 'lucide-react'
import type { ReactNode } from 'react'
import { MiniCurve } from '@/components/home/MiniCurve'
import type { ResponsePoint } from '@/types'

/** One target in the list: its name, the marks on it and its small curve. */
export function TargetRow({
  name,
  points,
  pressed,
  applied = false,
  tags,
  onClick,
}: {
  name: string
  points?: ResponsePoint[]
  pressed: boolean
  /** The correction is designed to this one now. */
  applied?: boolean
  tags?: ReactNode
  onClick: () => void
}) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      data-selected={pressed}
      onClick={onClick}
      title={name}
      className="nf-list-row w-full shrink-0 !py-1"
    >
      <CircleCheck
        className={pressed ? 'h-4 w-4 shrink-0' : 'invisible h-4 w-4 shrink-0'}
        aria-hidden="true"
      />
      {/* Marks go under the name, so they never cut it off. */}
      <span className="min-w-0 flex-1">
        <span className="block truncate">{name}</span>
        {Boolean(tags || applied) && (
          <span className="mt-0.5 flex flex-wrap gap-1">
            {tags}
            {applied && <span className="nf-tag">Applied</span>}
          </span>
        )}
      </span>
      {points && points.length > 1 && (
        <MiniCurve lines={[{ points }]} className="h-5 w-[72px] shrink-0" />
      )}
    </button>
  )
}

export function TargetGroup({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div role="group" aria-label={label} className="flex flex-col gap-px">
      <h3 className="px-2.5 pb-0.5 text-[11px] font-semibold text-[var(--nf-color-text-secondary)]">
        {label}
      </h3>
      {children}
    </div>
  )
}

/** The list at the left and the curve with its controls at the right. */
export const TARGET_COLUMNS =
  'grid flex-1 gap-3 md:grid-cols-[264px_minmax(0,1fr)] lg:grid-cols-[336px_minmax(0,1fr)]'
/** The list takes the height of the right side and scrolls inside it. */
export const TARGET_LIST_BOX = 'relative min-w-0 md:min-h-[420px]'
export const TARGET_LIST = 'nf-card flex flex-col gap-2 !p-2.5 md:absolute md:inset-0'
