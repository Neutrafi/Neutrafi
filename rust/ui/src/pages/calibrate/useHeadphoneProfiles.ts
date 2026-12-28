import { useEffect, useState } from 'react'
import * as api from '@/lib/api'
import type { ProfileSummary } from '@/types'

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
