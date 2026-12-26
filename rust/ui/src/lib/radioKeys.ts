import type { KeyboardEvent } from 'react'

/** One Tab stop per group; the arrow keys move to an option and choose it. */
export function radioKeys(count: number, index: number, choose: (index: number) => void) {
  return (event: KeyboardEvent<HTMLButtonElement>) => {
    const step =
      event.key === 'ArrowDown' || event.key === 'ArrowRight'
        ? 1
        : event.key === 'ArrowUp' || event.key === 'ArrowLeft'
          ? -1
          : 0
    if (step === 0) return
    event.preventDefault()
    const next = (index + step + count) % count
    const target = event.currentTarget.parentElement?.children[next]
    if (target instanceof HTMLElement) target.focus()
    choose(next)
  }
}
