import type { HubStateTone } from '@/pages/calibrate/calibrateMock'

/** Status pill tone (styles.css .nf-badge): status colours stay fixed, a draft uses the accent. */
const STATE_TONES: Record<HubStateTone, string> = {
  done: 'live',
  draft: 'accent',
  stale: 'warning',
}

export function StatePill({ tone, label }: { tone: HubStateTone; label: string }) {
  return (
    <span className="nf-badge !h-5 !gap-1.5 !px-2 !text-[10.5px]" data-tone={STATE_TONES[tone]}>
      <span className="nf-badge-dot !h-1.5 !w-1.5" aria-hidden="true" />
      {label}
    </span>
  )
}
