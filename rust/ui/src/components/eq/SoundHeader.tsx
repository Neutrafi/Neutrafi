import type { ReactNode } from 'react'

/** The one title line of the EQ tab: the name, the EQ | Target switch and the tools. */
export function SoundHeader({
  title,
  state,
  viewSwitch,
  tools,
}: {
  title: ReactNode
  state?: ReactNode
  viewSwitch: ReactNode
  tools?: ReactNode
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 min-[1100px]:grid min-[1100px]:grid-cols-[minmax(0,1fr)_auto_minmax(max-content,1fr)]">
      <div className="flex min-w-0 items-center gap-3">
        {title}
        {state !== undefined && (
          <span className="shrink-0 text-[12.5px] text-[var(--nf-color-text-secondary)]">
            {state}
          </span>
        )}
      </div>
      {viewSwitch}
      <div className="flex flex-wrap items-center justify-end gap-2.5">{tools}</div>
    </div>
  )
}

export const PAGE_TITLE = 'min-w-0 text-[26px] font-semibold leading-9 tracking-[-0.03em]'
