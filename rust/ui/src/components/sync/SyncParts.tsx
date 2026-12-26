import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Button, type ButtonProps } from '@/components/ui/button'
import { hostOpenUrl } from '@/lib/hostApi'
import { SYNC_GUIDE_URL } from '@/lib/sync'
import { cn, messageOf } from '@/lib/utils'

/** Runs one command at a time and keeps its error sentence. */
export function useAction(explain: (error: unknown) => string = messageOf) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const running = useRef(false)
  /** True when the work ended well. A second press while it runs does nothing. */
  const run = async (work: () => Promise<unknown>): Promise<boolean> => {
    if (running.current) return false
    running.current = true
    setBusy(true)
    setError(null)
    try {
      await work()
      return true
    } catch (caught) {
      setError(explain(caught))
      return false
    } finally {
      running.current = false
      setBusy(false)
    }
  }
  return { busy, error, setError, run }
}

/** A button that keeps the focus while it waits, and cannot be pressed then. */
export function WaitButton({
  waiting,
  onClick,
  className,
  ...props
}: ButtonProps & { waiting: boolean }) {
  return (
    <Button
      type="button"
      {...props}
      aria-disabled={waiting || undefined}
      className={cn(waiting && 'cursor-default opacity-45', className)}
      onClick={waiting ? undefined : onClick}
    />
  )
}

/** Opens the guide for a server of your own. The address is there to copy if that fails. */
export function GuideLink() {
  const { busy, error, run } = useAction()
  return (
    <>
      <WaitButton
        variant="link"
        className="inline h-auto p-0 text-[length:inherit]"
        waiting={busy}
        onClick={() => void run(() => hostOpenUrl(SYNC_GUIDE_URL))}
      >
        Open the guide
      </WaitButton>
      {error && (
        <span role="alert" className="block select-text break-words">
          The browser did not open. The guide is at {SYNC_GUIDE_URL}
        </span>
      )}
    </>
  )
}

export function Problem({ children }: { children: string | null }) {
  if (!children) return null
  return (
    <p role="alert" className="nf-note mt-3 break-words text-foreground" data-tone="danger">
      {children}
    </p>
  )
}

/**
 * Says something to a screen reader. The text comes in after the region is there,
 * else a new dialog says nothing.
 */
export function Announce({ children }: { children: string }) {
  const [said, setSaid] = useState('')
  useEffect(() => {
    const timer = setTimeout(() => setSaid(children), 150)
    return () => clearTimeout(timer)
  }, [children])
  return (
    <p role="status" className="sr-only">
      {said}
    </p>
  )
}

/** A name from a person or another computer: any length, any script. */
export function Name({ children }: { children: ReactNode }) {
  return <bdi className="break-words">{children}</bdi>
}

export const Text = ({ children, strong }: { children: ReactNode; strong?: boolean }) => (
  <p
    className={cn(
      'text-[12.5px] leading-[18px]',
      strong ? 'font-medium' : 'text-[var(--nf-color-text-secondary)]',
    )}
  >
    {children}
  </p>
)
