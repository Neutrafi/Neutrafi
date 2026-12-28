import { useEffect, useState } from 'react'
import * as api from '@/lib/api'
import type { HeadphoneCorrection, ProfileSummary } from '@/types'

/** Announced after this page saved, renamed or deleted a profile; the shell listens too. */
export const PROFILES_CHANGED = 'neutrafi:profiles-changed'

/** Saved headphone corrections, read from the profile store. `null` while loading. */
export function useHeadphoneProfiles(): ProfileSummary[] | null {
  const [profiles, setProfiles] = useState<ProfileSummary[] | null>(null)
  useEffect(() => {
    let cancelled = false
    const load = () => {
      api
        .profileList()
        .then((list) => {
          if (!cancelled)
            setProfiles(list.profiles.filter((profile) => profile.kind === 'headphone'))
        })
        .catch(() => {
          if (!cancelled) setProfiles([])
        })
    }
    load()
    window.addEventListener(PROFILES_CHANGED, load)
    return () => {
      cancelled = true
      window.removeEventListener(PROFILES_CHANGED, load)
    }
  }, [])
  return profiles
}

const sound = ({ bands, points, preampDb }: HeadphoneCorrection) =>
  JSON.stringify([bands, points, preampDb])

/**
 * Whether the saved profile `id` holds this correction. The id is made from the
 * file alone, and one file gives another correction for in-ear than for over-ear.
 */
export function useIsSaved(
  id: string | null,
  correction: HeadphoneCorrection | null,
  saved: ProfileSummary[] | null,
): boolean {
  const [held, setHeld] = useState<{ id: string; sound: string } | null>(null)
  const exists = saved?.some((profile) => profile.id === id) ?? false
  useEffect(() => {
    if (!id || !exists) return
    let cancelled = false
    api.profileGet(id).then(
      (profile) => {
        if (!cancelled && profile.correction.mode === 'headphone')
          setHeld({ id, sound: sound(profile.correction) })
      },
      // Not readable: "Use on" saves it again.
      () => undefined,
    )
    return () => {
      cancelled = true
    }
    // `saved` is a new list after every save.
  }, [id, exists, saved])
  return exists && held?.id === id && correction !== null && held.sound === sound(correction)
}
