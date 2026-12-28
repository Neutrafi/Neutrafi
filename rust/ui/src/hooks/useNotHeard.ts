import { useCorrection } from '@/hooks/useCorrection'
import { useMainSwitch } from '@/hooks/useMainSwitch'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import { SWITCH_IS_OFF, TURN_SWITCH_ON, blockedByOutput, needsSetup } from '@/lib/switchStatus'
import { SOUND_UNAVAILABLE } from '@/lib/hostApi'

export type NotHeard =
  /** The effect of the output needs setup; `EffectSetupNotice` says it. */
  | { setup: true; missed: string }
  | {
      setup: false
      text: string
      /** Why the last start failed, shown before the Retry button. */
      error: string | null
      fix: { label: string; run: () => void } | null
      busy: boolean
    }

/**
 * Why the sound does not follow a page right now, with the one button that
 * brings it back, or null when it is heard. `effect` ends the sentence, as in
 * "your EQ is not heard". A short hold of the bypass is not a reason, so the
 * page does not jump. Neither is a comparison, which leaves the EQ on. A
 * Windows output that keeps correction from running gets its own reason, and a
 * button only if one helps.
 */
export function useNotHeard(effect: string): NotHeard | null {
  const { enabled, latched, eqHeard, releaseBypass } = useCorrection()
  const { audio, busy, error, start } = useSystemAudio()
  const { canRun, perms, turn } = useMainSwitch()

  let reason: string
  let fix: { label: string; run: () => void } | null
  if (perms === null) return null
  if (canRun && enabled && !audio.running && blockedByOutput(audio.effectState)) {
    // The message about the output is a sentence of its own, so what is missed comes first.
    const missed = `${effect[0].toUpperCase()}${effect.slice(1)}.`
    return needsSetup(audio.effectState)
      ? { setup: true, missed }
      : { setup: false, text: `${missed} ${audio.message}`, error: null, fix: null, busy }
  }
  if (!enabled) {
    reason = SWITCH_IS_OFF
    fix = { label: TURN_SWITCH_ON, run: () => void turn(true) }
  } else if (!audio.running && audio.measuring) {
    // The audio starts again by itself; a start now is refused.
    reason = 'A measurement is running'
    fix = null
  } else if (!audio.running) {
    reason = error ? 'System audio did not start' : 'System audio is not running'
    fix = { label: error ? 'Retry' : 'Start', run: () => void start() }
  } else if (latched && !eqHeard) {
    reason = 'Bypass is on'
    fix = { label: 'End bypass', run: releaseBypass }
  } else return null

  return {
    setup: false,
    text: canRun ? `${reason}, so ${effect}.` : `${SOUND_UNAVAILABLE} So ${effect}.`,
    error: canRun && fix && !audio.running ? error : null,
    fix: canRun ? fix : null,
    busy,
  }
}
