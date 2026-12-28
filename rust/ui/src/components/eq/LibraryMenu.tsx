import { useEffect, useRef, useState, type ReactNode, type RefObject } from 'react'
import { ChevronDown, CircleCheck, MoreHorizontal, Plus, Search, Upload } from 'lucide-react'
import { MenuButton } from '@/components/eq/MenuButton'
import { PAGE_TITLE } from '@/components/eq/SoundHeader'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { entryMeta, EXPORT_FORMATS, filterEntries, FORMAT_BADGE } from '@/lib/eqLibrary'
import { cn, messageOf, unreadableNote } from '@/lib/utils'
import type { EqExportFormat, EqLibraryEntry } from '@/types'

interface LibraryMenuProps {
  /** The name of the EQ on screen: the page title and the button. */
  name: string
  triggerRef: RefObject<HTMLButtonElement | null>
  entries: EqLibraryEntry[]
  /** Saved files that are not in `entries` because they cannot be read. */
  unreadable: number
  error: string | null
  selectedId: string | null
  onSelect: (entry: EqLibraryEntry) => void
  onImport: () => void
  onNewEq: () => void
  onRename: (entry: EqLibraryEntry, name: string) => Promise<void>
  onDelete: (entry: EqLibraryEntry) => Promise<void>
  onExport: (entry: EqLibraryEntry, format: EqExportFormat) => void
}

/**
 * The EQ's name as the page title. It opens the library: saved and imported EQs.
 * Selecting an entry loads it into the editor.
 */
export function LibraryMenu({ name, triggerRef, ...library }: LibraryMenuProps) {
  const [open, setOpen] = useState(false)
  const rootRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!open) return
    const onPointer = (event: PointerEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false)
    }
    // A menu of an entry takes its own Escape first and stops it.
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      setOpen(false)
      triggerRef.current?.focus()
    }
    document.addEventListener('pointerdown', onPointer)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('pointerdown', onPointer)
      document.removeEventListener('keydown', onKey)
    }
  }, [open, triggerRef])

  /** Closes on the name, where the focus belongs after a choice. */
  const close = () => {
    setOpen(false)
    triggerRef.current?.focus({ preventScroll: true })
  }

  return (
    <div
      ref={rootRef}
      className="relative flex min-w-0"
      onBlur={(event) => {
        // No target: the window lost the focus, or the focused item was removed.
        const next = event.relatedTarget
        if (next && !event.currentTarget.contains(next)) setOpen(false)
      }}
    >
      <h1 className={PAGE_TITLE}>
        <button
          ref={triggerRef}
          type="button"
          aria-haspopup="dialog"
          aria-expanded={open}
          title={`${name} · EQ library`}
          onClick={() => setOpen((value) => !value)}
          className="flex max-w-full items-center gap-2 rounded-control px-2 text-left hover:bg-[var(--nf-color-action-ghost-bg-hover)] aria-expanded:bg-[var(--nf-color-action-ghost-bg-hover)]"
        >
          <span className="truncate">{name}</span>
          <ChevronDown
            className="h-4 w-4 shrink-0 text-[var(--nf-color-text-secondary)]"
            aria-hidden="true"
          />
        </button>
      </h1>
      {open && (
        <Library
          {...library}
          onSelect={(entry) => {
            close()
            library.onSelect(entry)
          }}
          onImport={() => {
            close()
            library.onImport()
          }}
          onNewEq={() => {
            close()
            library.onNewEq()
          }}
        />
      )}
    </div>
  )
}

function Library({
  entries,
  unreadable,
  error,
  selectedId,
  onSelect,
  onImport,
  onNewEq,
  onRename,
  onDelete,
  onExport,
}: Omit<LibraryMenuProps, 'name' | 'triggerRef'>) {
  const [query, setQuery] = useState('')
  const searchRef = useRef<HTMLInputElement>(null)
  const searching = query.trim() !== ''
  const mine = filterEntries(entries, 'my', query)
  const imported = filterEntries(entries, 'imported', query)
  const row = (entry: EqLibraryEntry) => (
    <EntryRow
      key={entry.id}
      entry={entry}
      selected={entry.id === selectedId}
      onSelect={onSelect}
      onRename={onRename}
      onDelete={onDelete}
      onExport={onExport}
      // The row's field or question goes away and would drop the focus.
      onDone={() => searchRef.current?.focus()}
    />
  )

  useEffect(() => searchRef.current?.focus(), [])

  return (
    <div
      role="dialog"
      aria-label="EQ library"
      className="nf-menu absolute left-0 top-full z-30 mt-1.5 max-h-[min(440px,calc(100dvh-180px))] w-[320px] !gap-3 !p-3"
      data-testid="eq-library"
    >
      <label className="relative block">
        <span className="sr-only">Search EQs</span>
        <Search
          className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-[var(--nf-color-text-tertiary)]"
          aria-hidden="true"
        />
        <Input
          ref={searchRef}
          type="search"
          value={query}
          placeholder="Search EQs"
          onChange={(event) => setQuery(event.target.value)}
          className="h-8 rounded-control border-[var(--nf-ink-line)] pl-8 text-[12.5px] shadow-[var(--nf-inset-recess)]"
        />
      </label>

      <div className="-mx-1 flex min-h-0 flex-col gap-3 overflow-y-auto px-1">
        <Section
          title="My EQ"
          empty={mine.length === 0 ? (searching ? 'No match' : 'Saved EQs appear here.') : null}
        >
          {mine.map(row)}
        </Section>

        <Section
          title="Imported"
          empty={
            imported.length === 0 ? (searching ? 'No match' : 'Imported files appear here.') : null
          }
        >
          {imported.map(row)}
        </Section>
        {unreadable > 0 && (
          <p className="px-2.5 text-[12px] text-[var(--nf-color-text-secondary)]">
            {unreadableNote(unreadable, 'EQ')}
          </p>
        )}
        {error && (
          <p role="alert" className="px-1 text-[11px] text-[var(--nf-color-feedback-danger)]">
            {error}
          </p>
        )}
      </div>

      <div className="flex justify-between gap-2 border-t border-[var(--nf-ink-line)] pt-3">
        <Button variant="secondary" onClick={onImport}>
          <Upload className="h-3.5 w-3.5" aria-hidden="true" />
          Import…
        </Button>
        <Button onClick={onNewEq}>
          <Plus className="h-3.5 w-3.5" aria-hidden="true" />
          New EQ
        </Button>
      </div>
    </div>
  )
}

function Section({
  title,
  empty,
  children,
}: {
  title: string
  empty: string | null
  children: ReactNode
}) {
  return (
    <section aria-label={title}>
      <h3 className="nf-group-label px-1">{title}</h3>
      {empty ? (
        <p className="px-2.5 py-1.5 text-[12px] text-[var(--nf-color-text-tertiary)]">{empty}</p>
      ) : (
        <ul className="mt-1.5 flex flex-col gap-0.5">{children}</ul>
      )}
    </section>
  )
}

function EntryRow({
  entry,
  selected,
  onSelect,
  onRename,
  onDelete,
  onExport,
  onDone,
}: {
  entry: EqLibraryEntry
  selected: boolean
  onSelect: (entry: EqLibraryEntry) => void
  onRename: (entry: EqLibraryEntry, name: string) => Promise<void>
  onDelete: (entry: EqLibraryEntry) => Promise<void>
  onExport: (entry: EqLibraryEntry, format: EqExportFormat) => void
  onDone: () => void
}) {
  const [mode, setMode] = useState<'view' | 'rename' | 'delete'>('view')
  const [name, setName] = useState(entry.name)
  const [error, setError] = useState('')

  const view = () => {
    setMode('view')
    onDone()
  }
  const run = async (action: () => Promise<void>) => {
    setError('')
    try {
      await action()
      view()
    } catch (caught) {
      setError(messageOf(caught))
    }
  }

  if (mode === 'rename') {
    return (
      <li className="flex flex-col gap-1 px-1 py-0.5">
        <form
          className="flex gap-1"
          onSubmit={(event) => {
            event.preventDefault()
            void run(() => onRename(entry, name))
          }}
        >
          <Input
            autoFocus
            aria-label={`New name for ${entry.name}`}
            value={name}
            onChange={(event) => setName(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== 'Escape') return
              // The library stays open.
              event.stopPropagation()
              view()
            }}
            className="h-8 rounded-control text-[12.5px]"
          />
          <Button type="submit" size="sm" disabled={!name.trim()}>
            Rename
          </Button>
        </form>
        {error && <p className="text-[11px] text-[var(--nf-color-feedback-danger)]">{error}</p>}
      </li>
    )
  }

  if (mode === 'delete') {
    return (
      <li className="nf-note flex-col gap-2" data-tone="danger">
        <p className="text-[12px] text-[var(--nf-color-text-primary)]">
          Delete “{entry.name}” from the library?
        </p>
        <div className="flex gap-1.5">
          <Button size="xs" variant="destructive" onClick={() => void run(() => onDelete(entry))}>
            Delete
          </Button>
          <Button size="xs" variant="secondary" autoFocus onClick={view}>
            Cancel
          </Button>
        </div>
        {error && <p className="text-[11px] text-[var(--nf-color-feedback-danger)]">{error}</p>}
      </li>
    )
  }

  return (
    <li className="group flex items-center gap-0.5">
      <button
        type="button"
        aria-current={selected ? 'true' : undefined}
        title={entryMeta(entry)}
        onClick={() => onSelect(entry)}
        data-selected={selected}
        className="nf-list-row"
      >
        <CircleCheck
          className={cn('h-4 w-4 shrink-0', !selected && 'invisible')}
          aria-hidden="true"
        />
        <span className="min-w-0 flex-1 truncate">{entry.name}</span>
        {entry.kind === 'imported' && entry.sourceFormat && (
          <span className="nf-tag">{FORMAT_BADGE[entry.sourceFormat]}</span>
        )}
      </button>
      <MenuButton
        label={`More actions for ${entry.name}`}
        variant="ghost"
        size="icon-sm"
        flyout
        items={[
          {
            label: 'Rename…',
            onSelect: () => {
              setName(entry.name)
              setMode('rename')
            },
          },
          ...EXPORT_FORMATS.map((format) => ({
            label: `Export as ${format.label}`,
            onSelect: () => onExport(entry, format.id),
          })),
          { label: 'Delete…', danger: true, onSelect: () => setMode('delete') },
        ]}
      >
        <MoreHorizontal className="h-3.5 w-3.5" aria-hidden="true" />
      </MenuButton>
    </li>
  )
}
