import { useEffect, useEffectEvent, useRef, useState, type DragEvent } from 'react'
import { Check, ChevronRight, Headphones } from 'lucide-react'
import { headphoneName } from '@/components/OnlineCredits'
import { Button } from '@/components/ui/button'
import { useOutputView } from '@/hooks/useOutputView'
import * as api from '@/lib/api'
import { eqOnlineCorrections, type OnlineHit } from '@/lib/eqOnlineApi'
import { messageOf } from '@/lib/utils'
import type { HeadphoneActions } from '@/pages/calibrate/CalibrateOverview'
import { ChosenFile, ChosenOnline, type FileChoice, type OnlineChoice } from './ChosenHeadphone'
import { FileArea } from './FileArea'
import { HeadphoneSearch } from './HeadphoneSearch'
import { SavedHeadphone } from './SavedHeadphone'
import type { OnlineHeadphones } from './useOnlineHeadphones'
import type { ProfileSummary } from '@/types'

type Choice = OnlineChoice | FileChoice | { kind: 'saved'; id: string }

async function readFileText(file: File): Promise<string> {
  if (typeof file.text === 'function') return file.text()
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onerror = () => reject(reader.error ?? new Error('Could not read the file'))
    reader.onload = () => resolve(String(reader.result ?? ''))
    reader.readAsText(file)
  })
}

const UNNAMED = 'My headphones'

/** The model a file is for. AutoEQ ends its names with the format, "HD 650 ParametricEQ.txt". */
function modelFromFile(name: string): string {
  return name.replace(/\.[^.]+$/, '').replace(/ (?:Parametric|Graphic|FixedBand)EQ$/i, '')
}

function importError(error: unknown) {
  return {
    message: messageOf(error),
    line: error instanceof api.ApiError ? error.line : undefined,
  }
}

export function HeadphonesSide({
  saved,
  online,
  onSaveProfile,
  onActivate,
  activeProfileId,
}: HeadphoneActions & {
  saved: ProfileSummary[] | null
  online: OnlineHeadphones
}) {
  const [choice, setChoice] = useState<Choice | null>(null)
  const { shown } = useOutputView()
  const outputName = shown?.name ?? 'this output'
  /** Counts what was chosen; an answer for an earlier choice is dropped. */
  const latest = useRef(0)

  const chooseOnline = async (hit: OnlineHit) => {
    const sourceId = online.source?.id
    if (!sourceId) return
    const turn = ++latest.current
    const next: OnlineChoice = { kind: 'online', hit, items: null, index: 0, error: null }
    setChoice(next)
    try {
      const items = await eqOnlineCorrections(sourceId, hit.id)
      if (turn === latest.current) setChoice({ ...next, items })
    } catch (error) {
      if (turn === latest.current) setChoice({ ...next, error: messageOf(error) })
    }
  }

  const readText = async (
    text: string,
    fileName: string,
    modelName: string,
    headphoneKind: FileChoice['headphoneKind'] = 'overEar',
  ) => {
    const turn = ++latest.current
    const base = { kind: 'file' as const, text, fileName, modelName, headphoneKind }
    try {
      // The import refuses an empty name, which a cleared field has.
      const correction = await api.headphoneImportText(
        text,
        modelName.trim() || UNNAMED,
        headphoneKind,
      )
      // Only the import answer for EQ files says whether the table is a measurement.
      const measured =
        correction.kind === 'response' &&
        (await api.eqImportPreview(text, fileName || undefined, headphoneKind).then(
          (preview) => preview.measured,
          () => false,
        ))
      if (turn === latest.current) setChoice({ ...base, correction, measured, error: null })
    } catch (error) {
      if (turn === latest.current) {
        setChoice({ ...base, correction: null, measured: false, error: importError(error) })
      }
    }
  }

  const readFile = async (file: File | undefined) => {
    if (!file) return
    try {
      await readText(await readFileText(file), file.name, modelFromFile(file.name))
    } catch (error) {
      setChoice({
        kind: 'file',
        text: '',
        fileName: file.name,
        modelName: '',
        headphoneKind: 'overEar',
        correction: null,
        measured: false,
        error: importError(error),
      })
    }
  }

  const onPaste = useEffectEvent((event: ClipboardEvent) => {
    const at = event.target instanceof Element ? event.target : null
    if (at?.closest('input, textarea, [contenteditable="true"]')) return
    if (document.querySelector('[aria-modal="true"]')) return
    const text = event.clipboardData?.getData('text/plain') ?? ''
    if (!text.trim()) return
    event.preventDefault()
    void readText(text, '', UNNAMED)
  })
  useEffect(() => {
    const listen = (event: ClipboardEvent) => onPaste(event)
    window.addEventListener('paste', listen)
    return () => window.removeEventListener('paste', listen)
  }, [])

  const drop = (event: DragEvent) => {
    if (!event.dataTransfer.types.includes('Files')) return
    event.preventDefault()
    if (event.type === 'drop') void readFile(event.dataTransfer.files[0])
  }

  const actions = { saved, outputName, onSaveProfile, onActivate, activeProfileId }
  const connected = online.enabled ? online.connected : null

  return (
    <div
      className="nf-card grid flex-1 gap-4 !p-4 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.43fr)]"
      data-testid="headphones-side"
      onDragOver={drop}
      onDrop={drop}
    >
      <div className="flex min-w-0 flex-col gap-3 px-4 py-4">
        <HeadphoneSearch
          online={online}
          chosenId={choice?.kind === 'online' ? choice.hit.id : null}
          onChoose={(hit) => void chooseOnline(hit)}
        >
          {connected && (
            <div className="nf-tile flex items-center gap-3 px-3 py-2.5" data-testid="connected">
              <span
                className="nf-control flex h-9 w-9 shrink-0 items-center justify-center rounded-full"
                aria-hidden="true"
              >
                <Headphones className="h-4 w-4" />
              </span>
              <div className="min-w-0 flex-1">
                <p className="truncate text-[13px] font-semibold" title={headphoneName(connected)}>
                  {headphoneName(connected)}
                </p>
                <p className="text-[12px] text-[var(--nf-color-text-secondary)]">
                  {shown?.connected && 'Connected now · '}
                  {connected.corrections}{' '}
                  {connected.corrections === 1 ? 'correction fits it' : 'corrections fit it'}
                </p>
              </div>
              <Button variant="secondary" size="sm" onClick={() => void chooseOnline(connected)}>
                Choose
              </Button>
            </div>
          )}
          {saved && saved.length > 0 && (
            <div className="flex min-h-0 flex-col gap-1">
              <h2 className="px-2 text-[12px] font-semibold text-[var(--nf-color-text-secondary)]">
                Your headphones
              </h2>
              <ul className="max-h-[200px] overflow-y-auto">
                {saved.map((profile) => {
                  const chosen = choice?.kind === 'saved' && choice.id === profile.id
                  return (
                    <li key={profile.id} data-testid="headphone-saved-item">
                      <button
                        type="button"
                        aria-pressed={chosen}
                        onClick={() => {
                          latest.current += 1
                          setChoice({ kind: 'saved', id: profile.id })
                        }}
                        className="flex w-full items-center gap-2 rounded-control px-3 py-2 text-left hover:bg-[var(--nf-ink-tint)] aria-pressed:bg-[var(--nf-ink-tint)]"
                      >
                        <span
                          className="min-w-0 flex-1 truncate text-[13px] font-medium"
                          title={profile.name}
                        >
                          {profile.name}
                        </span>
                        {activeProfileId === profile.id && (
                          <span className="nf-badge !h-5 !px-2 !text-[10.5px]" data-tone="live">
                            <span className="nf-badge-dot !h-1.5 !w-1.5" aria-hidden="true" />
                            On
                          </span>
                        )}
                        {chosen ? (
                          <Check className="h-4 w-4 shrink-0" aria-hidden="true" />
                        ) : (
                          <ChevronRight className="h-4 w-4 shrink-0" aria-hidden="true" />
                        )}
                      </button>
                    </li>
                  )
                })}
              </ul>
            </div>
          )}
        </HeadphoneSearch>
        <FileArea onFile={(file) => void readFile(file)} />
      </div>

      <div className="nf-tile flex min-h-[420px] min-w-0 flex-col p-5">
        {!choice && (
          <p className="m-auto max-w-[280px] text-center text-[13px] text-[var(--nf-color-text-secondary)]">
            Choose a headphone or a file to see its correction here.
          </p>
        )}
        {choice?.kind === 'online' && online.source && (
          <ChosenOnline
            key={choice.hit.id}
            choice={choice}
            source={online.source}
            onIndex={(index) => setChoice({ ...choice, index })}
            {...actions}
          />
        )}
        {choice?.kind === 'file' && (
          <ChosenFile
            choice={choice}
            onName={(modelName) => setChoice({ ...choice, modelName })}
            onHeadphoneKind={(kind) =>
              void readText(choice.text, choice.fileName, choice.modelName, kind)
            }
            {...actions}
          />
        )}
        {choice?.kind === 'saved' && (
          <SavedHeadphone
            key={choice.id}
            id={choice.id}
            onDeleted={() => setChoice(null)}
            {...actions}
          />
        )}
      </div>
    </div>
  )
}
