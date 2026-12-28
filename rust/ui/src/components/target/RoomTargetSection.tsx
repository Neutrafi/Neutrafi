import { useEffect, useMemo, useState, type ReactNode } from 'react'
import { CircleAlert } from 'lucide-react'
import { PAGE_TITLE, SoundHeader } from '@/components/eq/SoundHeader'
import { Button } from '@/components/ui/button'
import * as api from '@/lib/api'
import { roomApplyTarget, roomRedesign, type RoomDesignResult } from '@/lib/roomApi'
import {
  normalizeRoomTarget,
  roomPresetName,
  sameRoomTarget,
  saveRoomTargetAs,
} from '@/lib/roomTargets'
import type { Profile, RoomTarget } from '@/types'
import { cn, messageOf } from '@/lib/utils'
import { CustomTargetEditor, type CustomTargetDraft } from './CustomTargetEditor'
import { TargetLibrary } from './TargetLibrary'
import { useRoomTargetCatalog } from './useRoomTargetCatalog'

/**
 * Custom targets that are not saved yet, by profile: another tab closes this
 * page. Only Save and Cancel end one.
 */
const drafts = new Map<string, CustomTargetDraft & { base: RoomTarget }>()

/**
 * Sound › Target for a room profile: pick a target in the list, preview the re-design from
 * the stored measurement, then apply it or save it by name. Nothing is
 * measured again.
 */
export function RoomTargetSection({
  profile,
  onProfile,
  viewSwitch,
  soundNotice,
}: {
  profile: Profile
  onProfile: (profile: Profile) => void
  viewSwitch: ReactNode
  soundNotice?: ReactNode
}) {
  const correction = profile.correction.mode === 'room' ? profile.correction : null
  const storedKey = JSON.stringify(correction?.target ?? null)
  const stored = useMemo(
    () => normalizeRoomTarget(JSON.parse(storedKey) as RoomTarget | null),
    [storedKey],
  )
  const savedTargets = useMemo(() => correction?.savedTargets ?? [], [correction?.savedTargets])
  const { catalog, error: catalogError } = useRoomTargetCatalog()
  const [target, setTarget] = useState<RoomTarget>(() => drafts.get(profile.id)?.base ?? stored)
  const [preview, setPreview] = useState<RoomDesignResult | null>(null)
  const [previewError, setPreviewError] = useState<string | null>(null)
  const [applyState, setApplyState] = useState<'idle' | 'applying' | 'applied' | 'error'>('idle')
  const [applyError, setApplyError] = useState('')
  const [editing, setEditing] = useState(() => drafts.has(profile.id))
  const dirty = !sameRoomTarget(target, stored)

  // A new profile, or one saved elsewhere, resets the choice to what it stores.
  const resetKey = `${profile.id}|${storedKey}`
  const [seenKey, setSeenKey] = useState(resetKey)
  if (seenKey !== resetKey) {
    setSeenKey(resetKey)
    setTarget(stored)
  }

  const targetKey = JSON.stringify(target)
  // A finished correction holds no measurement to aim at a target.
  const finished = !correction?.target
  useEffect(() => {
    if (finished) return
    let cancelled = false
    roomRedesign(profile.id, JSON.parse(targetKey) as RoomTarget).then(
      (design) => {
        if (cancelled) return
        setPreview(design)
        setPreviewError(null)
      },
      (error: unknown) => {
        if (!cancelled) setPreviewError(messageOf(error))
      },
    )
    return () => {
      cancelled = true
    }
  }, [profile.id, targetKey, finished])

  const apply = async () => {
    setApplyState('applying')
    setApplyError('')
    try {
      onProfile(await roomApplyTarget(profile.id, target))
      setApplyState('applied')
    } catch (error) {
      setApplyState('error')
      setApplyError(messageOf(error))
    }
  }

  const saveAs = async (name: string, saved: RoomTarget = target) => {
    if (!correction) return
    const result = saveRoomTargetAs(savedTargets, name, saved)
    if (!result.ok) throw new Error(result.error)
    onProfile(
      await api.profileSave({
        ...profile,
        correction: { ...correction, savedTargets: result.list },
      }),
    )
  }

  // Saved like "Save as…", then selected for preview and Apply.
  const saveCustom = async (name: string, custom: RoomTarget) => {
    await saveAs(name, custom)
    setTarget(custom)
    closeEditor()
  }

  const closeEditor = () => {
    drafts.delete(profile.id)
    setEditing(false)
  }

  const deleteSaved = async (name: string) => {
    if (!correction) return
    onProfile(
      await api.profileSave({
        ...profile,
        correction: {
          ...correction,
          savedTargets: savedTargets.filter((saved) => saved.name !== name),
        },
      }),
    )
  }

  /** The title line of the page, with the notices under it. */
  const head = (title: string, state?: string, tools?: ReactNode) => (
    <>
      <SoundHeader
        title={
          <h1 className={cn(PAGE_TITLE, 'truncate')} title={title} data-testid="target-graph-title">
            {title}
          </h1>
        }
        state={state}
        viewSwitch={viewSwitch}
        tools={tools}
      />
      {soundNotice}
      {previewError && (
        <p role="alert" className="nf-note" data-tone="danger">
          <CircleAlert aria-hidden="true" />
          Could not preview this target: {previewError}
        </p>
      )}
    </>
  )

  if (!correction) return null
  if (finished) {
    return (
      <>
        {head('Target')}
        <p className="nf-note" data-testid="room-target-finished">
          This Profile is a finished correction, so it has no Target. To aim for one, measure the
          room or import a room measurement.
        </p>
      </>
    )
  }
  const cardName = (preset: RoomTarget['preset']) =>
    catalog?.find((card) => card.id === preset)?.name ?? roomPresetName(preset)
  const appliedName = stored.custom
    ? (savedTargets.find((saved) => sameRoomTarget(saved.target, stored))?.name ?? 'Custom')
    : cardName(stored.preset)

  if (editing) {
    return (
      <div className="flex flex-1 flex-col gap-2.5" data-testid="room-target-section">
        {head('Target')}
        <CustomTargetEditor
          base={target}
          baseName={cardName(target.preset)}
          initialName={savedTargets.find((saved) => sameRoomTarget(saved.target, target))?.name}
          draft={drafts.get(profile.id)}
          onDraft={(draft) => drafts.set(profile.id, { ...draft, base: target })}
          onSave={saveCustom}
          onCancel={closeEditor}
        />
      </div>
    )
  }

  return (
    <div className="flex flex-1 flex-col gap-2.5" data-testid="room-target-section">
      <TargetLibrary
        catalog={catalog}
        catalogError={catalogError}
        target={target}
        onTarget={setTarget}
        measured={preview?.measured}
        predicted={preview?.corrected}
        savedTargets={savedTargets}
        onSaveAs={(name) => saveAs(name)}
        onDeleteSaved={deleteSaved}
        onCustom={() => setEditing(true)}
        applied={stored}
        header={(title, compare) =>
          head(title, dirty ? 'previewing · not applied' : 'applied', compare)
        }
        footer={
          <div
            data-testid="room-target-bar"
            className="nf-card flex flex-wrap items-center justify-between gap-3 !px-4 !py-2.5"
          >
            <div className="min-w-0">
              <p className="text-[13px] font-semibold">
                {dirty ? 'Previewing · not applied' : `Applied · ${appliedName}`}
              </p>
              <p className="text-[11.5px] text-[var(--nf-color-text-secondary)]">
                Applying does not measure again.
              </p>
              {(applyState === 'error' || (applyState === 'applied' && !dirty)) && (
                <p
                  role={applyState === 'error' ? 'alert' : 'status'}
                  className={cn(
                    'mt-0.5 text-[11px]',
                    applyState === 'error'
                      ? 'text-[var(--nf-color-feedback-danger)]'
                      : 'text-[var(--nf-color-feedback-live)]',
                  )}
                >
                  {applyState === 'error'
                    ? `Could not apply: ${applyError}`
                    : `Applied to ${profile.name}.`}
                </p>
              )}
            </div>
            <Button onClick={() => void apply()} disabled={!dirty || applyState === 'applying'}>
              {applyState === 'applying' ? 'Applying…' : 'Apply'}
            </Button>
          </div>
        }
      />
    </div>
  )
}
