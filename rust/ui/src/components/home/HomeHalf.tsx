import { ChevronDown, type LucideIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { cn } from '@/lib/utils'

/** One of the two halves under the curve of Home. An empty one steps back. */
export function HomeHalf({
  label,
  icon: Icon,
  empty = false,
  actions,
  children,
  testId,
}: {
  label: string
  icon: LucideIcon
  empty?: boolean
  actions?: ReactNode
  children: ReactNode
  testId: string
}) {
  return (
    <section
      aria-label={label}
      data-testid={testId}
      className={cn(
        'relative flex min-h-[260px] min-w-0 flex-col rounded-[18px] border p-4 pt-3',
        empty
          ? 'border-[var(--nf-color-border-subtle)] bg-[color-mix(in_srgb,var(--nf-color-text-primary)_2.5%,transparent)]'
          : 'border-[color-mix(in_srgb,var(--nf-glass-rim)_70%,transparent)] bg-[color-mix(in_srgb,var(--nf-color-text-primary)_5.5%,transparent)] shadow-[inset_0_1px_0_var(--nf-glass-spec)]',
      )}
    >
      <div className="flex min-h-8 items-start justify-between gap-2">
        <h3 className="flex items-center gap-2 pt-0.5 text-[12px] font-semibold leading-4 text-[var(--nf-color-text-secondary)]">
          <Icon className="h-4 w-4 shrink-0" aria-hidden="true" />
          {label}
        </h3>
        {actions ? <div className="flex shrink-0 items-center gap-2">{actions}</div> : null}
      </div>
      {children}
    </section>
  )
}

/** The trigger of the menu that picks another correction or EQ. */
export const NAME_BUTTON =
  'h-7 max-w-full justify-start gap-1 px-1.5 text-[15px] font-semibold tracking-[-0.01em]'

export function MenuName({ children }: { children: string }) {
  return (
    <>
      <span className="truncate">{children}</span>
      <ChevronDown
        className="h-3.5 w-3.5 shrink-0 text-[var(--nf-color-text-tertiary)]"
        aria-hidden="true"
      />
    </>
  )
}
