import {
  useEffect,
  useReducer,
  useRef,
  useState,
  type DragEvent,
  type KeyboardEvent,
  type ReactNode,
} from 'react'
import { CircleAlert, CircleCheck } from 'lucide-react'
import { ApoPanel } from '@/components/ApoPanel'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { BandRow } from '@/components/eq/BandRow'
import { EqFooter, type Compare } from '@/components/eq/EqFooter'
import { FirstBand, StartTargets } from '@/components/eq/FirstUse'
import { ImportSheet, readSource } from '@/components/eq/ImportSheet'
import { LibraryMenu } from '@/components/eq/LibraryMenu'
import { MenuButton } from '@/components/eq/MenuButton'
import { SoundHeader } from '@/components/eq/SoundHeader'
import { UndoButtons } from '@/components/eq/UndoButtons'
import { GraphicEq } from '@/components/GraphicEq'
import { EqGraph, EqGraphHelp } from '@/components/EqGraph'
import { useEqEntry } from '@/hooks/useEqEntry'
import { useOutputView } from '@/hooks/useOutputView'
import { defaultBand, defaultSettings, heardBands, sameEq } from '@/lib/eq'
import { canAddBand, selectionReducer } from '@/lib/eqGraph'
import { EXPORT_FORMATS, exportEq, type ImportChoice, type ImportSource } from '@/lib/eqLibrary'
import type { OnlineAttribution } from '@/lib/eqOnlineApi'
import type { TargetPresetId } from '@/lib/target'
import { cn, messageOf } from '@/lib/utils'
import type {
  EqExportFormat,
  GlobalEq,
  HeadphoneCorrection,
  ParametricBand,
  UiState,
} from '@/types'

export type EditorMode = 'parametric' | 'graphic' | 'text'

const MODES: ReadonlyArray<{ id: EditorMode; label: string }> = [
  { id: 'parametric', label: 'Parametric' },
  { id: 'graphic', label: 'Graphic' },
  { id: 'text', label: 'Text' },
]

export interface EqWorkspaceProps {
  snapshot: UiState
  canUndo: boolean
  canRedo: boolean
  onUndo: () => void
  onRedo: () => void
  onReset: () => void
  onPreamp: (value: number) => void
  onGraphicBand: (index: number, gainDb: number) => void
  onBand: (index: number, patch: Partial<ParametricBand>) => void
  onPreviewBand: (index: number, patch: Partial<ParametricBand>) => void
  onCommitBands: () => void
  onAddBand: (band?: ParametricBand) => void
  onRemoveBand: (index: number) => void
  onApplyApo: (text: string) => Promise<void>
  onExportApo: () => Promise<string>
  /** Loads a library entry, or a new EQ for a null entry, into the editor and the engine. */
  onLoadEntry: (eq: GlobalEq, entryId: string | null, message: string) => Promise<void>
  /** Records the library entry the EQ belongs to; the sound does not change. */
  onEntry: (entryId: string | null) => Promise<void>
  /** Plays `eq` (or the editor's EQ for null) without changing the editor. */
  onAudition: (eq: GlobalEq | null) => Promise<void>
  onSaveHeadphoneProfile: (
    correction: HeadphoneCorrection,
    online?: OnlineAttribution,
  ) => Promise<unknown>
  /** The EQ | Target switch of the title line. */
  viewSwitch: ReactNode
  /** Why the sound does not follow this page, if it does not. */
  soundNotice?: ReactNode
  /**
   * Opens the Target view with that preset, from the first use. Absent where the
   * room correction holds the target, so these would not be heard.
   */
  onTarget?: (id: TargetPresetId) => void
}

function isEditable(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  return target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName)
}

/** The EQ tab's EQ view: the title line, one large graph and the rows under it. */
export function EqWorkspace({
  snapshot,
  canUndo,
  canRedo,
  onUndo,
  onRedo,
  onReset,
  onPreamp,
  onGraphicBand,
  onBand,
  onPreviewBand,
  onCommitBands,
  onAddBand,
  onRemoveBand,
  onApplyApo,
  onExportApo,
  onLoadEntry,
  onEntry,
  onAudition,
  onSaveHeadphoneProfile,
  viewSwitch,
  soundNotice,
  onTarget,
}: EqWorkspaceProps) {
  const { settings, entryId } = snapshot
  const { live, playing, shown } = useOutputView()
  const [mode, setMode] = useState<EditorMode>('parametric')
  const [compare, setCompare] = useState<Compare>('B')
  /** The last import as Correction: for which output, and its filters. */
  const [corrected, setCorrected] = useState<{ output?: string; filters: string } | null>(null)
  const [importOpen, setImportOpen] = useState<{ source: ImportSource | null } | null>(null)
  const [dropping, setDropping] = useState(false)
  const [selection, dispatchSelection] = useReducer(selectionReducer, { selected: null })
  const nameRef = useRef<HTMLButtonElement>(null)
  const graphRef = useRef<HTMLDivElement>(null)

  /** Any edit while playing A returns the engine to B first. */
  const endCompare = () => {
    if (compare !== 'A') return
    setCompare('B')
    void onAudition(null).catch(() => undefined)
  }
  const entry = useEqEntry({
    snapshot,
    onLoadEntry,
    onEntry,
    onSaveHeadphoneProfile,
    onReplace: endCompare,
  })
  const { library, selected, dirty, notice, setNotice } = entry
  const bands = settings.parametric.bands
  const parametricCount = heardBands(settings).length
  const activeBand =
    selection.selected !== null && selection.selected < bands.length
      ? selection.selected
      : bands.length > 0
        ? 0
        : null
  const untouched = selected === null && sameEq(settings, defaultSettings())
  /** No bands and nothing saved: the page shows the ways to start. */
  const firstUse = bands.length === 0 && library.entries.length === 0 && untouched
  const name = selected?.name ?? 'Untitled EQ'
  const state = [
    ...(bands.length > 0 ? [`${bands.length} ${bands.length === 1 ? 'band' : 'bands'}`] : []),
    selected === null ? 'not saved' : dirty ? 'unsaved edits' : 'saved',
  ].join(' · ')
  /** Why A and B cannot be compared by ear now, or null when they can. */
  const compareBlocked = !live
    ? `A and B can be compared on the output that plays${playing ? `, ${playing.name}` : ''}.`
    : selected === null
      ? 'Save or pick an EQ to compare'
      : null

  // Leaving the page ends compare mode on B: the engine plays the editor again.
  const auditionRef = useRef(onAudition)
  const compareRef = useRef(compare)
  useEffect(() => {
    auditionRef.current = onAudition
    compareRef.current = compare
  })
  useEffect(
    () => () => {
      if (compareRef.current === 'A') void auditionRef.current(null)
    },
    [],
  )

  // Pasting EQ text anywhere on the page (outside a field) opens the import sheet.
  const importOpenNow = importOpen !== null
  useEffect(() => {
    if (importOpenNow) return
    const onPaste = (event: ClipboardEvent) => {
      if (isEditable(event.target)) return
      const text = event.clipboardData?.getData('text/plain') ?? ''
      if (!text.trim()) return
      event.preventDefault()
      setImportOpen({
        source: { text, name: null, size: new TextEncoder().encode(text).length, origin: 'pasted' },
      })
    }
    window.addEventListener('paste', onPaste)
    return () => window.removeEventListener('paste', onPaste)
  }, [importOpenNow])

  const edit =
    <Args extends unknown[], Result>(fn: (...args: Args) => Result) =>
    (...args: Args) => {
      endCompare()
      return fn(...args)
    }

  const chooseCompare = async (next: Compare) => {
    if (next === 'A' && compareBlocked !== null) return
    setCompare(next)
    try {
      await onAudition(next === 'A' && selected ? selected.eq : null)
    } catch (error) {
      setCompare('B')
      setNotice(`Could not play that version: ${messageOf(error)}`)
    }
  }

  const saveCurrent = async () => {
    if (!(await entry.save())) return
    endCompare()
    // Save is disabled now and would drop the focus; the name says what was saved.
    nameRef.current?.focus({ preventScroll: true })
  }

  const runExport = async (eq: GlobalEq, format: EqExportFormat, name: string) => {
    setNotice('')
    try {
      await exportEq(eq, format, name)
    } catch (error) {
      setNotice(messageOf(error))
    }
  }

  const onImport = async (choice: ImportChoice) => {
    // A failure keeps the sheet open with the error.
    await entry.importChoice(choice)
    setImportOpen(null)
    endCompare()
    setCorrected(
      choice.target === 'eq'
        ? null
        : { output: shown?.id, filters: JSON.stringify(heardBands(choice.preview.eq)) },
    )
  }

  const addBand = (band = defaultBand()) => {
    if (!canAddBand(bands.length)) return
    edit(onAddBand)(band)
    dispatchSelection({ type: 'added', index: bands.length })
  }

  const removeBand = (index: number) => {
    edit(onRemoveBand)(index)
    dispatchSelection({ type: 'removed', index, remaining: bands.length - 1 })
    // Keep keyboard users on the graph: focus the neighbouring node.
    requestAnimationFrame(() => {
      const nodes = graphRef.current?.querySelectorAll<HTMLElement>('[data-band-index]')
      if (!nodes || nodes.length === 0) return
      nodes[Math.min(index, nodes.length - 1)]?.focus()
    })
  }

  const onDragOver = (event: DragEvent<HTMLDivElement>) => {
    if (!event.dataTransfer.types.includes('Files')) return
    event.preventDefault()
    setDropping(true)
  }
  const onDrop = (event: DragEvent<HTMLDivElement>) => {
    event.preventDefault()
    setDropping(false)
    const file = event.dataTransfer.files[0]
    if (!file) return
    void readSource(file, 'dropped').then((source) => setImportOpen({ source }))
  }
  const onDragLeave = (event: DragEvent<HTMLDivElement>) => {
    if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDropping(false)
  }

  const modeKeys = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    const next =
      event.key === 'ArrowRight' ? index + 1 : event.key === 'ArrowLeft' ? index - 1 : null
    if (next === null) return
    event.preventDefault()
    const target = MODES[(next + MODES.length) % MODES.length]
    setMode(target.id)
    document.getElementById(`eq-mode-${target.id}`)?.focus()
  }

  return (
    <div
      className={cn(
        'flex flex-1 flex-col gap-2.5 rounded-card',
        dropping && 'ring-2 ring-[var(--accent)]',
      )}
      onDragOver={onDragOver}
      onDragLeave={onDragLeave}
      onDrop={onDrop}
      data-testid="eq-workspace"
    >
      <SoundHeader
        title={
          <LibraryMenu
            name={name}
            triggerRef={nameRef}
            entries={library.entries}
            unreadable={library.unreadable}
            error={library.error}
            selectedId={entryId}
            onSelect={(picked) => void entry.loadEntry(picked)}
            onImport={() => setImportOpen({ source: null })}
            onNewEq={() => void entry.newEq()}
            onRename={async (renamed, name) => {
              await library.rename(renamed, name)
            }}
            onDelete={async (deleted) => {
              await library.remove(deleted)
              if (deleted.id !== entryId) return
              endCompare()
              await onEntry(null)
            }}
            onExport={(saved, format) => void runExport(saved.eq, format, saved.name)}
          />
        }
        state={state}
        viewSwitch={viewSwitch}
        tools={
          <>
            <UndoButtons
              canUndo={canUndo}
              canRedo={canRedo}
              onUndo={edit(onUndo)}
              onRedo={edit(onRedo)}
            />
            <div className="nf-segmented nf-segmented-md" role="group" aria-label="Editor mode">
              {MODES.map((item, index) => (
                <button
                  key={item.id}
                  id={`eq-mode-${item.id}`}
                  type="button"
                  className="nf-segment"
                  aria-pressed={mode === item.id}
                  tabIndex={mode === item.id ? 0 : -1}
                  onKeyDown={(event) => modeKeys(event, index)}
                  onClick={() => setMode(item.id)}
                >
                  {item.label}
                </button>
              ))}
            </div>
            <MenuButton
              label="Export EQ"
              disabled={untouched}
              items={EXPORT_FORMATS.map((format) => ({
                label: format.label,
                onSelect: () => void runExport(settings, format.id, selected?.name ?? 'EQ'),
              }))}
            >
              Export
            </MenuButton>
          </>
        }
      />

      {soundNotice}
      {notice && (
        <p role="alert" className="nf-note" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          {notice}
        </p>
      )}
      {corrected && corrected.output === shown?.id && (
        <p role="status" className="nf-note">
          <CircleCheck aria-hidden="true" />
          <span>
            Set as the correction of {shown?.name ?? 'this output'}.
            {parametricCount > 0 &&
              corrected.filters === JSON.stringify(heardBands(settings)) &&
              ' The same filters also play as your EQ.'}
          </span>
        </p>
      )}
      {!live && (
        <p id="eq-compare-blocked" className="nf-meta">
          {compareBlocked}
        </p>
      )}

      {mode === 'parametric' && (
        <>
          <div ref={graphRef} className="nf-card relative min-h-[280px] flex-1">
            <div className="absolute inset-2">
              <EqGraph
                settings={settings}
                response={snapshot.response}
                responseRight={snapshot.responseRight}
                selected={activeBand}
                onSelect={(index) => dispatchSelection({ type: 'select', index })}
                onPreview={edit(onPreviewBand)}
                onCommit={onCommitBands}
                onAdd={addBand}
                onRemove={removeBand}
              />
            </div>
            <div className="absolute left-14 top-1.5">
              <EqGraphHelp
                engine={`${snapshot.stageCount} ${snapshot.stageCount === 1 ? 'stage' : 'stages'} · curve at ${(snapshot.sampleRate / 1000).toFixed(0)} kHz`}
              />
            </div>
            {firstUse && (
              <FirstBand onAdd={() => addBand()} onImport={() => setImportOpen({ source: null })} />
            )}
          </div>
          {!firstUse && (
            <BandRow
              bands={bands}
              selected={activeBand}
              onSelect={(index) => dispatchSelection({ type: 'select', index })}
              onAdd={() => addBand()}
              onChange={edit(onBand)}
              onRemove={removeBand}
            />
          )}
          {firstUse && onTarget && <StartTargets onTarget={onTarget} />}
        </>
      )}

      {mode === 'graphic' && (
        <div className="nf-card flex min-h-[280px] flex-1 flex-col !p-4">
          {parametricCount > 0 && (
            <PlatformNote className="mb-3">
              {parametricCount === 1
                ? '1 parametric band also plays. These sliders add to it.'
                : `${parametricCount} parametric bands also play. These sliders add to them.`}
            </PlatformNote>
          )}
          <div className="flex-1">
            <GraphicEq settings={settings.graphic} enabled onChange={edit(onGraphicBand)} />
          </div>
        </div>
      )}

      {mode === 'text' && (
        <div className="nf-card flex min-h-[280px] flex-1 flex-col !p-4">
          <ApoPanel onApply={edit(onApplyApo)} onExport={onExportApo} />
        </div>
      )}

      <EqFooter
        preampDb={settings.preampDb}
        suggestedDb={snapshot.suggestedPreampDb}
        onPreamp={edit(onPreamp)}
        compare={compare}
        compareBlocked={compareBlocked}
        live={live}
        onCompare={(next) => void chooseCompare(next)}
        untouched={untouched}
        dirty={dirty}
        onReset={edit(onReset)}
        onSave={() => void saveCurrent()}
      />

      {importOpen && (
        <ImportSheet
          initial={importOpen.source}
          onClose={() => setImportOpen(null)}
          onImport={onImport}
        />
      )}
    </div>
  )
}
