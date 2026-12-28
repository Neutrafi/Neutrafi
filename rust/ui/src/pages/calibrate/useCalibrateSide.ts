import { useState } from 'react'
import { useOutputView } from '@/hooks/useOutputView'
import { FLAT_PROFILE_ID } from '@/lib/profiles'
import type { ProfileSummary } from '@/types'

export type CalibrateSide = 'speakers' | 'headphones'

export const SIDE_CHOICE_KEY = 'neutrafi.calibrate.side'

interface Choice {
  output: string
  side: CalibrateSide
}

function savedChoice(): Choice | null {
  try {
    return JSON.parse(window.sessionStorage.getItem(SIDE_CHOICE_KEY) ?? 'null') as Choice | null
  } catch {
    return null
  }
}

/**
 * The side of /calibrate: the one the person picked for this output, else the
 * one that fits it. The app knows a headphone by its headphone correction, or,
 * without any correction, by the match of its name in the saved headphone list.
 * Once it opened Headphones for an output it stays there: turning the correction
 * off must not take the page away.
 */
export function useCalibrateSide({
  activeProfileId,
  saved,
  matched,
}: {
  activeProfileId: string | null
  /** Saved headphone corrections; null while they are read. */
  saved: ProfileSummary[] | null
  matched: boolean
}): [CalibrateSide, (side: CalibrateSide) => void] {
  const { shown } = useOutputView()
  const [choice, setChoice] = useState(savedChoice)
  const [headphoneOutput, setHeadphoneOutput] = useState<string | null>(null)
  const output = shown?.id ?? ''
  // A pick ends when the window shows another output.
  if (choice && shown && choice.output !== shown.id) {
    setChoice(null)
    window.sessionStorage.removeItem(SIDE_CHOICE_KEY)
  }
  const correction = shown ? shown.sound.correction : activeProfileId
  const headphone =
    saved?.some(({ id }) => id === correction) === true ||
    ((!correction || correction === FLAT_PROFILE_ID) && matched)
  if (headphone && headphoneOutput !== output) setHeadphoneOutput(output)
  const pick = (side: CalibrateSide) => {
    const next = { output, side }
    setChoice(next)
    window.sessionStorage.setItem(SIDE_CHOICE_KEY, JSON.stringify(next))
  }
  const opened = headphone || headphoneOutput === output ? 'headphones' : 'speakers'
  return [choice?.side ?? opened, pick]
}
