import { useEffect, useState } from 'react'
import { OnlineCredits } from '@/components/OnlineCredits'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import * as api from '@/lib/api'
import { releaseRefine } from '@/lib/capturePersistence'
import { outputsUsing, renameProfile } from '@/lib/profileManage'
import { parseOnlineCredit } from '@/lib/profiles'
import { messageOf } from '@/lib/utils'
import type { HeadphoneActions } from '@/pages/calibrate/CalibrateOverview'
import { CorrectionCurve, PanelFooter, PanelTitle, UseButton } from './CorrectionPanel'
import { PROFILES_CHANGED } from './useHeadphoneProfiles'
import type { Profile } from '@/types'

/** A saved headphone correction: turn it on, rename it or delete it. */
export function SavedHeadphone({
  id,
  outputName,
  onActivate,
  activeProfileId,
  onDeleted,
}: Pick<HeadphoneActions, 'onActivate' | 'activeProfileId'> & {
  id: string
  outputName: string
  onDeleted: () => void
}) {
  const [profile, setProfile] = useState<Profile | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [name, setName] = useState<string | null>(null)
  /** The outputs that play it, while the question to delete is open. */
  const [usedOn, setUsedOn] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    api.profileGet(id).then(
      (next) => {
        if (!cancelled) setProfile(next)
      },
      (e: unknown) => {
        if (!cancelled) setError(messageOf(e))
      },
    )
    return () => {
      cancelled = true
    }
  }, [id])

  const alert = error && (
    <p role="alert" className="text-[12px] text-[var(--nf-color-feedback-danger)]">
      {error}
    </p>
  )
  if (!profile || profile.correction.mode !== 'headphone') {
    return (
      alert || (
        <p role="status" className="text-[13px] text-[var(--nf-color-text-secondary)]">
          Loading…
        </p>
      )
    )
  }
  const { correction } = profile
  const origin = profile.provenance[0]
  const credit = origin && parseOnlineCredit(origin.source, origin.licence)

  const run = async (task: () => Promise<void>) => {
    setError(null)
    try {
      await task()
      window.dispatchEvent(new Event(PROFILES_CHANGED))
    } catch (e: unknown) {
      setError(messageOf(e))
    }
  }

  const rename = () => {
    const next = name?.trim()
    if (!next) {
      setError('A profile needs a name.')
      return
    }
    void run(async () => {
      setProfile(await api.profileSave(renameProfile(await api.profileGet(id), next)))
      setName(null)
    })
  }

  const remove = () =>
    void run(async () => {
      await api.profileDelete(id)
      // A failed release only leaves recordings behind; the profile is gone.
      await releaseRefine(id).catch(() => undefined)
      onDeleted()
    })

  return (
    <>
      {name === null ? (
        <PanelTitle>{profile.name}</PanelTitle>
      ) : (
        <form
          className="flex flex-wrap items-center gap-2"
          onSubmit={(event) => {
            event.preventDefault()
            rename()
          }}
        >
          <Input
            aria-label={`Name for ${profile.name}`}
            autoFocus
            maxLength={80}
            value={name}
            onChange={(event) => setName(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Escape') setName(null)
            }}
            className="min-w-0 flex-1"
          />
          <Button type="submit" size="sm">
            Save
          </Button>
          <Button type="button" size="sm" variant="ghost" onClick={() => setName(null)}>
            Cancel
          </Button>
        </form>
      )}
      <p className="text-[13px] text-[var(--nf-color-text-secondary)]">1 correction.</p>
      {usedOn === null ? (
        name === null && (
          <div className="mt-3 flex gap-2">
            <Button variant="secondary" size="sm" onClick={() => setName(profile.name)}>
              Rename
            </Button>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => void outputsUsing(id).then(setUsedOn)}
            >
              Delete
            </Button>
          </div>
        )
      ) : (
        <div
          role="group"
          aria-label="Confirm delete"
          data-tone="danger"
          className="nf-notice mt-3 flex flex-wrap items-center gap-2 px-3 py-2"
        >
          <span className="mr-auto text-[12px]">
            Delete {profile.name}? {usedOn && `${usedOn} will play without a correction. `}This
            cannot be undone.
          </span>
          <Button size="sm" variant="destructive" onClick={remove}>
            Delete profile
          </Button>
          <Button size="sm" variant="ghost" autoFocus onClick={() => setUsedOn(null)}>
            Cancel
          </Button>
        </div>
      )}
      <CorrectionCurve
        correction={correction}
        facts={
          credit
            ? [
                credit.details,
                `${correction.bands.length} ${correction.bands.length === 1 ? 'filter' : 'filters'}`,
              ]
            : [`From ${correction.source}`]
        }
      />
      {alert}
      <PanelFooter
        credits={
          credit && <OnlineCredits credit={credit} onError={(e) => setError(messageOf(e))} />
        }
      >
        <UseButton
          profileId={id}
          name={profile.name}
          outputName={outputName}
          activeProfileId={activeProfileId}
          save={null}
          onActivate={onActivate}
        />
      </PanelFooter>
    </>
  )
}
