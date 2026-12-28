import { useState, type FormEvent } from 'react'
import { Save } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { MAX_SAVED_TARGETS, sameRoomTarget, type SavedRoomTarget } from '@/lib/roomTargets'
import { messageOf } from '@/lib/utils'
import type { RoomTarget } from '@/types'
import { TargetGroup, TargetRow } from './TargetRow'
import { useRoomTargetCurve } from './useRoomTargetCatalog'

/** The targets saved with this room, as the last group of the list. */
export function SavedTargetList({
  saved,
  target,
  applied,
  onTarget,
  onDelete,
}: {
  saved: SavedRoomTarget[]
  target: RoomTarget
  applied?: RoomTarget
  onTarget: (target: RoomTarget) => void
  /** Delete a saved target; absent hides "Delete…". Rejects with a message to show. */
  onDelete?: (name: string) => Promise<void>
}) {
  /** The saved target the question is about. */
  const [deleting, setDeleting] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const chosen = saved.find((entry) => sameRoomTarget(entry.target, target))

  if (saved.length === 0) return null

  const remove = async (entry: string) => {
    setError(null)
    try {
      await onDelete?.(entry)
      setDeleting(null)
    } catch (reason) {
      setError(messageOf(reason))
    }
  }

  return (
    <TargetGroup label="Saved targets">
      {saved.map((entry) => (
        <SavedRow
          key={entry.name}
          entry={entry}
          pressed={sameRoomTarget(entry.target, target)}
          applied={applied !== undefined && sameRoomTarget(entry.target, applied)}
          onTarget={onTarget}
        />
      ))}
      {onDelete && chosen && !deleting && (
        <Button
          variant="ghost"
          size="sm"
          className="self-start"
          onClick={() => setDeleting(chosen.name)}
        >
          Delete…
        </Button>
      )}
      {deleting && (
        <div className="nf-note mt-1 shrink-0 flex-col gap-2" data-tone="danger">
          <p className="text-[12px] text-[var(--nf-color-text-primary)]">
            Delete “{deleting}” from this room?
          </p>
          <div className="flex gap-1.5">
            <Button size="xs" variant="destructive" onClick={() => void remove(deleting)}>
              Delete
            </Button>
            <Button size="xs" variant="secondary" onClick={() => setDeleting(null)}>
              Cancel
            </Button>
          </div>
        </div>
      )}
      {error && (
        <p role="alert" className="text-[11px] text-[var(--nf-color-feedback-danger)]">
          {error}
        </p>
      )}
    </TargetGroup>
  )
}

function SavedRow({
  entry,
  pressed,
  applied,
  onTarget,
}: {
  entry: SavedRoomTarget
  pressed: boolean
  applied: boolean
  onTarget: (target: RoomTarget) => void
}) {
  return (
    <TargetRow
      name={entry.name}
      points={useRoomTargetCurve(entry.target)}
      pressed={pressed}
      applied={applied}
      onClick={() => onTarget(entry.target)}
    />
  )
}

/** "Save as…": keeps the target on screen by name. */
export function SaveTargetAs({
  saved,
  onSaveAs,
}: {
  saved: SavedRoomTarget[]
  /** Rejects with a message to show. */
  onSaveAs: (name: string) => Promise<void>
}) {
  const [naming, setNaming] = useState(false)
  const [name, setName] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const full = saved.length >= MAX_SAVED_TARGETS

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    setSaving(true)
    setError(null)
    try {
      await onSaveAs(name)
      setNaming(false)
      setName('')
    } catch (reason) {
      setError(messageOf(reason))
    } finally {
      setSaving(false)
    }
  }

  return (
    <div className="ml-auto flex min-w-0 flex-col items-end gap-1">
      {naming ? (
        <form className="flex items-center gap-2" onSubmit={(event) => void submit(event)}>
          <Input
            aria-label="Target name"
            value={name}
            maxLength={64}
            autoFocus
            onChange={(event) => setName(event.target.value)}
            className="h-7 min-w-0 text-[12px]"
          />
          <Button
            type="submit"
            size="sm"
            disabled={saving || name.trim().length === 0}
            title={name.trim() ? undefined : 'Enter a name first.'}
          >
            {saving ? 'Saving…' : 'Save target'}
          </Button>
          <Button type="button" variant="ghost" size="sm" onClick={() => setNaming(false)}>
            Cancel
          </Button>
        </form>
      ) : (
        <Button
          variant="secondary"
          size="sm"
          onClick={() => setNaming(true)}
          disabled={full}
          title={full ? `At most ${MAX_SAVED_TARGETS} saved targets` : undefined}
        >
          <Save className="h-3.5 w-3.5" aria-hidden="true" />
          Save as…
        </Button>
      )}
      {error && (
        <p role="alert" className="text-[11px] text-[var(--nf-color-feedback-danger)]">
          {error}
        </p>
      )}
    </div>
  )
}
