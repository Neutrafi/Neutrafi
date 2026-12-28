import { useRef } from 'react'
import { AlertTriangle, Check, ChevronLeft, ChevronRight, Volume2 } from 'lucide-react'
import { Button } from '@/components/ui/button'
import {
  MAX_TRANSLATION_DEVICES,
  TRANSLATION_DEVICES,
  USER_FILE_DEVICE_ID,
  type EmulationControls,
} from '@/lib/emulation'
import { cn } from '@/lib/utils'
import { DeviceArt } from './DeviceArt'

const ROWS = [{ id: null, name: 'Your sound' }, ...TRANSLATION_DEVICES]

/** Your sound, the devices and your file, with the round Prev and Next go through. */
export function DeviceList({
  controls,
  marks,
  message,
  disabled,
  onPlay,
  onMark,
  onFile,
  onStep,
}: {
  controls: EmulationControls
  marks: readonly string[]
  message: string | null
  disabled: boolean
  onPlay: (device: string | null) => void
  onMark: (device: string) => void
  onFile: (file: File) => void
  onStep: (direction: 1 | -1) => void
}) {
  const input = useRef<HTMLInputElement>(null)
  const empty = marks.length === 0
  const { file } = controls

  return (
    <fieldset
      disabled={disabled}
      aria-label="Devices"
      className={cn('nf-card flex min-h-0 min-w-0 flex-col p-2.5', disabled && 'opacity-55')}
    >
      <input
        ref={input}
        type="file"
        accept=".txt,.cfg,text/plain"
        className="sr-only"
        tabIndex={-1}
        aria-label="Equalizer APO filter file"
        data-testid="emulation-file"
        onChange={(event) => {
          const chosen = event.target.files?.[0]
          if (chosen) onFile(chosen)
          event.target.value = ''
        }}
      />
      <ul className="flex flex-1 flex-col gap-1">
        {ROWS.map(({ id, name }) => {
          const playing = controls.device === id
          const isFile = id === USER_FILE_DEVICE_ID
          const label = isFile && file ? file.name : name
          const marked = id !== null && marks.includes(id)
          return (
            <li
              key={id ?? 'yours'}
              data-playing={playing}
              className={cn(
                'flex min-h-10 flex-1 items-center gap-1 rounded-[14px] pr-1.5',
                playing ? 'nf-accent-fill' : 'hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
              )}
            >
              <button
                type="button"
                aria-pressed={playing}
                title={isFile && file ? file.name : undefined}
                onClick={() => (isFile && !file ? input.current?.click() : onPlay(id))}
                className="flex min-w-0 flex-1 items-center gap-2 self-stretch rounded-[14px] pl-2.5 text-left lg:gap-3"
              >
                <DeviceArt device={id} className="h-[30px] w-10 shrink-0 lg:w-[50px]" />
                <span
                  className={cn(
                    'min-w-0 flex-1 truncate text-[14px]',
                    playing ? 'font-semibold' : 'font-medium',
                  )}
                >
                  {label}
                </span>
                {playing && !disabled && (
                  <Volume2 className="h-4 w-4 shrink-0" aria-hidden="true" />
                )}
              </button>
              {isFile && (
                <Button
                  variant={playing ? 'ghost' : 'secondary'}
                  size="sm"
                  // The playing row is filled: the button takes its ink.
                  className={cn('shrink-0 px-2', playing && 'border border-current text-inherit')}
                  onClick={() => input.current?.click()}
                >
                  {file ? 'Choose another' : 'Choose file'}
                </Button>
              )}
              {id !== null && (
                <button
                  type="button"
                  role="checkbox"
                  aria-checked={marked}
                  aria-label={`Include ${name} in Prev and Next`}
                  title={isFile && !file ? 'Choose a file first' : undefined}
                  disabled={isFile && !file}
                  onClick={() => onMark(id)}
                  className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full disabled:opacity-45"
                >
                  <span
                    className={cn(
                      'flex h-[18px] w-[18px] items-center justify-center rounded-full border border-current',
                      !marked && 'opacity-45',
                    )}
                  >
                    {marked && <Check className="h-3 w-3" aria-hidden="true" />}
                  </span>
                </button>
              )}
            </li>
          )
        })}
      </ul>

      {message && (
        <p role="status" className="nf-note mt-2" data-tone="warning">
          <AlertTriangle aria-hidden="true" />
          <span className="min-w-0 break-words">{message}</span>
        </p>
      )}
      <div className="mt-2 flex flex-wrap items-center gap-2 border-t border-[var(--nf-ink-line)] px-1 pt-2.5 lg:px-2.5">
        <p className="mr-auto text-[12.5px] font-semibold text-[var(--nf-color-text-secondary)]">
          {marks.length} of {MAX_TRANSLATION_DEVICES} picked
          {empty && (
            <span id="emulation-empty-reason" className="block">
              Pick a device for Prev and Next
            </span>
          )}
        </p>
        <Button
          variant="secondary"
          size="sm"
          onClick={() => onStep(-1)}
          disabled={empty}
          aria-describedby={empty ? 'emulation-empty-reason' : undefined}
        >
          <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
          Prev
        </Button>
        <Button
          variant="secondary"
          size="sm"
          onClick={() => onStep(1)}
          disabled={empty}
          aria-describedby={empty ? 'emulation-empty-reason' : undefined}
        >
          Next
          <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
        </Button>
      </div>
    </fieldset>
  )
}
