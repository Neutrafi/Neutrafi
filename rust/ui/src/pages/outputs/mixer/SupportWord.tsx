import { SUPPORT_WORDS, type Support } from '@/lib/mixerApi'
import { cn } from '@/lib/utils'

/** Whether a control is verified on real hardware, in one word. */
export function SupportWord({ support }: { support: Support }) {
  return (
    <span
      className={cn(
        'whitespace-nowrap text-[10.5px] leading-4 text-[var(--nf-color-text-tertiary)]',
        support === 'tested' && 'text-[var(--nf-color-text-primary)]',
      )}
    >
      {SUPPORT_WORDS[support]}
    </span>
  )
}
