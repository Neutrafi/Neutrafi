import { clsx, type ClassValue } from 'clsx'
import { twMerge } from 'tailwind-merge'

/** Six digits as `123 456`, like the phone shows them. */
export function formatCode(code: string): string {
  return `${code.slice(0, 3)} ${code.slice(3)}`
}

/** What a list says about files it cannot show, or null when it shows them all. */
export function unreadableNote(
  count: number,
  kind: 'profile' | 'EQ' | 'microphone file',
): string | null {
  if (count === 0) return null
  return count === 1
    ? `1 ${kind} could not be read. It is damaged or from a newer Neutrafi.`
    : `${count} ${kind}s could not be read. They are damaged or from a newer Neutrafi.`
}

/** The text of anything that was thrown. `call` in `api.ts` words the internal errors. */
export function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs))
}
