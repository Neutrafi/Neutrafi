import { CircleAlert, FlaskConical, Plus } from 'lucide-react'
import { useState, type ReactNode } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { GroupCard } from '@/components/outputs/GroupCard'
import { EmptyState } from '@/components/EmptyState'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input } from '@/components/ui/input'
import {
  createGroup,
  deleteGroup,
  setGroupDestinationMuted,
  setGroupDestinationTrim,
  setGroupPlaying,
  type OutputGroup,
  type OutputsState,
} from '@/lib/outputsApi'
import { groupsNote } from '@/lib/platform'
import { messageOf } from '@/lib/utils'

function CreateGroupDialog({
  state,
  onClose,
  onCreated,
}: {
  state: OutputsState
  onClose: () => void
  onCreated: (state: OutputsState) => void
}) {
  const [name, setName] = useState('')
  const [selected, setSelected] = useState<string[]>([])
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  const toggle = (routeId: string, checked: boolean) => {
    setSelected((current) =>
      checked ? [...current, routeId] : current.filter((entry) => entry !== routeId),
    )
    setError(null)
  }

  const submit = async () => {
    setBusy(true)
    setError(null)
    try {
      const next = await createGroup(name, selected)
      onCreated(next)
      onClose()
    } catch (caught) {
      setError(messageOf(caught))
    } finally {
      setBusy(false)
    }
  }

  return (
    <AccessibleDialog
      title="New group"
      description="Groups play the same mix on several outputs. Devices must already share a sample rate."
      eyebrow="Experimental"
      onClose={onClose}
      testId="new-group-dialog"
      closeLabel="Close new group"
      footer={
        <>
          <Button type="button" variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button
            type="button"
            disabled={busy || selected.length < 2 || !name.trim()}
            title={
              !name.trim()
                ? 'Enter a name first.'
                : selected.length < 2
                  ? 'Pick two or more routes first.'
                  : undefined
            }
            onClick={() => void submit()}
          >
            {busy ? 'Creating…' : 'Create group'}
          </Button>
        </>
      }
    >
      <label htmlFor="group-name" className="nf-group-label">
        Name
      </label>
      <Input
        id="group-name"
        data-autofocus
        className="mt-1.5"
        placeholder="Studio pair"
        value={name}
        onChange={(event) => {
          setName(event.target.value)
          setError(null)
        }}
      />
      <p className="nf-group-label mt-4">Destinations · pick two or more</p>
      <ul className="mt-2 space-y-1.5" aria-label="Group destination routes">
        {state.routes.map((route) => {
          const device = state.devices.find((entry) => entry.id === route.deviceId)
          const id = `group-route-${route.id}`
          return (
            <li
              key={route.id}
              className="nf-well flex items-center gap-2.5 px-3 py-2"
              data-selected={selected.includes(route.id)}
            >
              <Checkbox
                id={id}
                checked={selected.includes(route.id)}
                disabled={route.unavailable}
                onCheckedChange={(checked) => toggle(route.id, checked === true)}
              />
              <label htmlFor={id} className="min-w-0 flex-1">
                <span className="block truncate text-[13px] font-medium">{route.name}</span>
                <span className="block text-[11.5px] text-[var(--nf-color-text-tertiary)]">
                  <bdi>{device?.name ?? 'Missing device'}</bdi> ·{' '}
                  {device ? `${(device.sampleRate / 1000).toFixed(1)} kHz` : '—'}
                </span>
              </label>
              {route.unavailable && (
                <span className="text-[11.5px] font-medium text-[var(--nf-color-feedback-danger)]">
                  Unavailable
                </span>
              )}
            </li>
          )
        })}
      </ul>
      {/* The line stays when it is empty: a centred dialog that changes its height moves its buttons. */}
      <p className="mt-2 min-h-[18px] text-[12px] leading-[18px] font-medium text-[var(--nf-color-feedback-warning)]">
        {selected.length === 1 && 'Pick one more route.'}
      </p>
      {error && (
        <p role="alert" className="nf-note mt-3" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          {error}
        </p>
      )}
    </AccessibleDialog>
  )
}

export function GroupsView({
  state,
  sound,
  onState,
  onNotice,
}: {
  state: OutputsState
  sound: (id: string) => ReactNode
  onState: (state: OutputsState) => void
  onNotice: (message: string) => void
}) {
  const supported = state.capabilities?.groups ?? true
  const [creating, setCreating] = useState(false)
  const [deleting, setDeleting] = useState<OutputGroup | null>(null)
  const [busy, setBusy] = useState(false)
  // Whether a group has one sound for all its outputs; else each output keeps its own.
  const oneSound = state.capabilities?.groupSound ?? state.platform === 'mac'

  const run = async (action: () => Promise<OutputsState>, notice?: string) => {
    try {
      onState(await action())
      if (notice) onNotice(notice)
    } catch (error) {
      onNotice(messageOf(error))
    }
  }

  return (
    <div className="mt-5">
      <div className="flex flex-wrap items-center justify-between gap-2 px-1">
        <div className="flex flex-wrap items-center gap-2.5">
          <h2 className="text-[15px] font-semibold">Groups</h2>
          {supported && (
            <>
              <span className="nf-badge" data-tone="measuring">
                <FlaskConical className="h-3.5 w-3.5" aria-hidden="true" />
                Experimental
              </span>
              <p className="nf-meta">
                {oneSound ? 'One sound for all its outputs' : 'Each output plays its own sound'} ·
                devices must share a sample rate
              </p>
            </>
          )}
        </div>
        {supported && (
          <Button type="button" variant="secondary" size="sm" onClick={() => setCreating(true)}>
            <Plus className="h-3.5 w-3.5" aria-hidden="true" />
            New group
          </Button>
        )}
      </div>

      {!supported && (
        <PlatformNote className="mt-3" tone="warning" title="Groups are not available here">
          {groupsNote(state.platform) ?? 'This version cannot play on several devices at once.'}
        </PlatformNote>
      )}

      {state.groups.length === 0 ? (
        supported && (
          <div className="mt-3">
            <EmptyState
              title="No groups"
              body="Groups play the same mix on several outputs. Pick two or more routes with a shared clock."
              icon={<FlaskConical className="h-5 w-5" aria-hidden="true" />}
              action={
                <Button type="button" size="sm" onClick={() => setCreating(true)}>
                  New group
                </Button>
              }
            />
          </div>
        )
      ) : (
        <div className="mt-3 grid gap-3">
          {state.groups.map((group) => (
            <GroupCard
              key={group.id}
              group={group}
              sound={oneSound ? sound(group.id) : undefined}
              destinationSound={oneSound ? undefined : sound}
              routes={state.routes}
              disabled={!supported}
              onTogglePlaying={() => void run(() => setGroupPlaying(group.id, !group.playing))}
              onDestinationMuted={(routeId, muted) =>
                void run(() => setGroupDestinationMuted(group.id, routeId, muted))
              }
              onDestinationTrim={(routeId, trimDb) =>
                void run(() => setGroupDestinationTrim(group.id, routeId, trimDb))
              }
              onDelete={() => setDeleting(group)}
            />
          ))}
        </div>
      )}

      {supported && (
        <PlatformNote className="mt-3" tone="warning" title="Experimental">
          Playing for hours is not tested yet. All devices of a group must use the same sample rate.
          Stop the group before you change it.
          {state.platform === 'win' &&
            ' Apps play to the first output and the others get a copy a moment later, so an app that you send to another output is heard on the others too.'}
        </PlatformNote>
      )}

      {creating && supported && (
        <CreateGroupDialog
          state={state}
          onClose={() => setCreating(false)}
          onCreated={(next) => {
            onState(next)
            onNotice('Group created. Press Play to hear it on all its outputs.')
          }}
        />
      )}

      {deleting && (
        <AccessibleDialog
          title={`Delete “${deleting.name}”?`}
          description={`${
            oneSound
              ? 'The group and its own sound settings are removed. Its routes and devices stay.'
              : 'The group is removed. Its routes, its devices and their sound stay.'
          } If the group is playing, the sound goes back to the output in use.`}
          eyebrow="Groups"
          onClose={() => setDeleting(null)}
          testId="delete-group-dialog"
          closeLabel="Close delete group"
          widthClass="max-w-[440px]"
          footer={
            <>
              <Button type="button" variant="secondary" onClick={() => setDeleting(null)}>
                Cancel
              </Button>
              <Button
                type="button"
                variant="destructive"
                disabled={busy}
                onClick={() => {
                  setBusy(true)
                  void run(() => deleteGroup(deleting.id), 'Group deleted.').finally(() => {
                    setBusy(false)
                    setDeleting(null)
                  })
                }}
              >
                Delete
              </Button>
            </>
          }
        >
          <p className="text-[12.5px] leading-5 text-[var(--nf-color-text-secondary)]">
            Each destination returns to its own route. No device settings are changed.
          </p>
        </AccessibleDialog>
      )}
    </div>
  )
}
