import type { ReactNode } from 'react'
import { cn } from '@/lib/utils'

/** Panel frame shared by the Settings sections added in W16. */
export function SettingsPanel({
  id,
  title,
  intro,
  children,
}: {
  id: string
  title: string
  intro?: string
  children: ReactNode
}) {
  return (
    <div data-testid={`settings-${id}`} className="flex flex-col gap-4">
      <div>
        <h2 className="text-[17px] font-semibold leading-6">{title}</h2>
        {intro && (
          <p className="mt-1 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
            {intro}
          </p>
        )}
      </div>
      {children}
    </div>
  )
}

export function SettingsCard({
  title,
  children,
  className,
  ...rest
}: {
  title?: string
  children: ReactNode
  className?: string
  'data-testid'?: string
}) {
  return (
    <section className={cn('nf-card p-5', className)} aria-label={title} {...rest}>
      {title && <h3 className="mb-2 text-[13px] font-semibold">{title}</h3>}
      {children}
    </section>
  )
}

/** One label/value line with an optional leading icon and trailing action. */
export function Row({
  label,
  icon,
  children,
  action,
}: {
  label: ReactNode
  icon?: ReactNode
  children?: ReactNode
  action?: ReactNode
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1 border-t border-[var(--nf-color-border-subtle)] py-2 first:border-t-0 first:pt-0 last:pb-0">
      <div className="flex min-w-0 flex-1 basis-60 items-start gap-3">
        {icon}
        <div className="min-w-0 flex-1">
          <p className="break-words text-[13px] font-medium">{label}</p>
          {Boolean(children) && (
            <div className="break-words text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
              {children}
            </div>
          )}
        </div>
      </div>
      {Boolean(action) && (
        <div className="flex max-w-full flex-wrap items-center gap-2">{action}</div>
      )}
    </div>
  )
}

export { messageOf } from '@/lib/utils'
