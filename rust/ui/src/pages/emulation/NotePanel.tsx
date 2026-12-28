import { useCallback, useEffect, useRef, useState } from 'react'
import { ArrowLeft, Check } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Textarea } from '@/components/ui/textarea'
import { buildEmulationReport, type EmulationControls } from '@/lib/emulation'
import { readPref, writePref } from '@/lib/uiPrefs'

/** The note survives leaving the tab; it is never sent or saved in a profile. */
export const EMULATION_NOTE_KEY = 'neutrafi.emulation.note.v1'

/** A note on what you heard, and the report made of it and the settings. */
export function NotePanel({ controls }: { controls: EmulationControls }) {
  const [note, setNote] = useState(() => {
    const saved = readPref<unknown>(EMULATION_NOTE_KEY, '')
    return typeof saved === 'string' ? saved : ''
  })
  // The settings the report was built from; a later change makes it out of date.
  const [built, setBuilt] = useState<{ from: EmulationControls; text: string } | null>(null)
  const report = built?.from === controls ? built.text : null

  // The button pressed goes away with its view, so the new view takes the focus.
  const view = useRef<HTMLElement | null>(null)
  const setView = useCallback((node: HTMLElement | null) => {
    view.current = node
  }, [])
  const moveFocus = useRef(false)
  useEffect(() => {
    if (!moveFocus.current) return
    moveFocus.current = false
    view.current?.focus()
  }, [report])

  return (
    <div className="flex min-w-0 flex-col">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        {report === null ? (
          <label htmlFor="emulation-note" className="text-[14.5px] font-semibold">
            Note
          </label>
        ) : (
          <h2 className="text-[14.5px] font-semibold">Report</h2>
        )}
        {report !== null && (
          <p role="status" className="text-[12px] font-medium">
            Report ready below · nothing uploaded
          </p>
        )}
      </div>
      {report === null ? (
        <Textarea
          ref={setView}
          id="emulation-note"
          className="mt-2 min-h-[96px] flex-1 resize-none"
          value={note}
          placeholder="What did you hear? (optional)"
          onChange={(event) => {
            const next = event.target.value
            setNote(next)
            writePref(EMULATION_NOTE_KEY, next)
          }}
        />
      ) : (
        // As high as the note field, however long the report is.
        <div className="relative mt-2 min-h-[96px] flex-1">
          <pre
            ref={setView}
            tabIndex={0}
            aria-label="Report preview"
            className="absolute inset-0 overflow-auto whitespace-pre-wrap break-words rounded-panel bg-[var(--nf-color-surface-sunken)] p-3 font-[family-name:var(--nf-font-code)] text-[11.5px] leading-[17px] text-[var(--nf-color-text-secondary)] shadow-[var(--nf-inset-recess)]"
          >
            {report}
          </pre>
        </div>
      )}
      <div className="mt-2 flex flex-wrap items-center justify-between gap-2">
        <span className="text-[12px] text-[var(--nf-color-text-secondary)]">Not uploaded</span>
        {report === null ? (
          <Button
            variant="secondary"
            onClick={() => {
              moveFocus.current = true
              setBuilt({ from: controls, text: buildEmulationReport(controls, note) })
            }}
          >
            <Check className="h-3.5 w-3.5" aria-hidden="true" />
            Build report
          </Button>
        ) : (
          <Button
            variant="secondary"
            onClick={() => {
              moveFocus.current = true
              setBuilt(null)
            }}
          >
            <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
            Back to note
          </Button>
        )}
      </div>
    </div>
  )
}
