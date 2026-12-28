import { useState } from 'react'
import { RotateCcw } from 'lucide-react'
import { PreampPanel } from '@/components/PreampPanel'
import { Button } from '@/components/ui/button'

export type Compare = 'A' | 'B'

/** The lowest row in every editor mode: preamp, A or B, Reset and Save. */
export function EqFooter({
  preampDb,
  suggestedDb,
  onPreamp,
  compare,
  compareBlocked,
  live,
  onCompare,
  untouched,
  dirty,
  onReset,
  onSave,
}: {
  preampDb: number
  suggestedDb: number
  onPreamp: (value: number) => void
  compare: Compare
  /** Why A cannot play now, or null when it can. */
  compareBlocked: string | null
  /** Whether the output on screen plays. */
  live: boolean
  onCompare: (next: Compare) => void
  /** Nothing is set and nothing is saved: there is nothing to reset or save. */
  untouched: boolean
  dirty: boolean
  onReset: () => void
  onSave: () => void
}) {
  const [confirmReset, setConfirmReset] = useState(false)

  return (
    <>
      {confirmReset && (
        <div
          role="group"
          aria-label="Confirm reset"
          data-tone="danger"
          className="nf-notice flex flex-wrap items-center gap-2 px-3 py-2"
        >
          <span className="mr-auto text-[12px]">
            Reset to flat? The bands and preamp in the editor are replaced.
          </span>
          <Button
            size="sm"
            variant="destructive"
            onClick={() => {
              setConfirmReset(false)
              onReset()
            }}
          >
            Reset to flat
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setConfirmReset(false)}>
            Cancel
          </Button>
        </div>
      )}

      <section
        aria-label="Preamp, compare and save"
        className="nf-card flex flex-wrap items-center gap-x-4 gap-y-2 !px-4 !py-2.5"
      >
        <PreampPanel
          preampDb={preampDb}
          suggestedDb={suggestedDb}
          onChange={onPreamp}
          onAuto={() => onPreamp(suggestedDb)}
        />
        <div
          className="nf-segmented nf-segmented-md"
          role="group"
          aria-label="Compare version"
          aria-describedby={live ? undefined : 'eq-compare-blocked'}
        >
          <button
            type="button"
            className="nf-segment"
            aria-pressed={compare === 'A'}
            disabled={compareBlocked !== null}
            title={compareBlocked ?? undefined}
            onClick={() => onCompare('A')}
          >
            A · saved
          </button>
          <button
            type="button"
            className="nf-segment"
            aria-pressed={compare === 'B'}
            disabled={!live}
            title={live ? undefined : (compareBlocked ?? undefined)}
            onClick={() => onCompare('B')}
          >
            B · edits
          </button>
        </div>
        <div className="ml-auto flex gap-2">
          <Button variant="secondary" disabled={untouched} onClick={() => setConfirmReset(true)}>
            <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
            Reset
          </Button>
          <Button className="min-w-[96px]" onClick={onSave} disabled={untouched || !dirty}>
            Save
          </Button>
        </div>
      </section>
    </>
  )
}
