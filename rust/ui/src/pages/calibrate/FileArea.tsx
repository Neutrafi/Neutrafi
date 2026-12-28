import { useRef } from 'react'
import { Button } from '@/components/ui/button'

/** Where an own correction file comes in; it can also be dropped or pasted. */
export function FileArea({ onFile }: { onFile: (file: File | undefined) => void }) {
  const inputRef = useRef<HTMLInputElement>(null)
  return (
    <div className="mt-auto flex flex-col gap-2">
      <div className="flex items-center gap-3 rounded-panel border-[1.5px] border-dashed border-[color-mix(in_srgb,var(--nf-color-text-primary)_25%,transparent)] px-4 py-2.5">
        <div className="min-w-0 flex-1">
          <p className="text-[13px] font-semibold">Have a file?</p>
          <p className="text-[12px] text-[var(--nf-color-text-secondary)]">
            Drop it here, or paste the text
          </p>
        </div>
        <input
          ref={inputRef}
          type="file"
          accept=".txt,.csv,text/plain,text/csv"
          className="sr-only"
          tabIndex={-1}
          aria-label="Headphone correction file"
          data-testid="headphone-file"
          onChange={(event) => {
            onFile(event.target.files?.[0])
            event.target.value = ''
          }}
        />
        <Button
          variant="secondary"
          size="sm"
          data-testid="import-headphone-button"
          onClick={() => inputRef.current?.click()}
        >
          Choose…
        </Button>
      </div>
      <details className="text-[11.5px] leading-4 text-[var(--nf-color-text-secondary)]">
        <summary className="min-h-7 cursor-pointer select-none py-1.5 font-medium text-[var(--nf-accent-ink)] hover:underline">
          Which files work?
        </summary>
        <ul className="mt-1 max-h-[180px] space-y-1.5 overflow-y-auto">
          <li>
            AutoEQ ParametricEQ or GraphicEQ files, a text file of frequency and gain, or a
            measurement of the headphone with a raw column.
          </li>
          <li>Boost is limited to +20 dB and cut to −20 dB.</li>
          <li>A bad line is reported with its line number.</li>
          <li>
            ParametricEQ needs a Preamp line (a fixed gain set before the filters) and PK (peak),
            LSC (low shelf) or HSC (high shelf) filters.
          </li>
          <li>
            GraphicEQ files and tables are curves. Neutrafi keeps every point and fits ten filters
            to the curve.
          </li>
          <li>
            A gain table is used as it is. A raw table is a measurement: Neutrafi makes the
            correction from it, with up to +6 dB of boost.
          </li>
          <li>Duplicate or out-of-order frequencies are rejected.</li>
          <li>Your file stays on this computer.</li>
        </ul>
      </details>
    </div>
  )
}
