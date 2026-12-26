import { useCallback } from 'react'

import { makeMessage } from '../protocol/messages'
import type { RemoteSession } from '../protocol/session'

/** The controls on Home: each sends one command, and the desktop answers with its new state. */
export function useDesktopControls(session: RemoteSession, nextId: (prefix: string) => string) {
  const setVolume = useCallback(
    (volume: number) => {
      session.send(makeMessage(nextId('m'), 'set_volume', { volume }))
    },
    [nextId, session],
  )

  const setMute = useCallback(
    (mute: boolean) => {
      session.send(makeMessage(nextId('m'), 'set_mute', { mute }))
    },
    [nextId, session],
  )

  const setNeutrafi = useCallback(
    (enabled: boolean) => {
      session.send(makeMessage(nextId('m'), 'set_neutrafi', { enabled }))
    },
    [nextId, session],
  )

  const bypassHold = useCallback(() => {
    session.send(makeMessage(nextId('m'), 'bypass_hold', {}))
  }, [nextId, session])

  const bypassRelease = useCallback(() => {
    session.send(makeMessage(nextId('m'), 'bypass_release', {}))
  }, [nextId, session])

  const switchProfile = useCallback(
    (profileId: string) => {
      session.send(makeMessage(nextId('m'), 'switch_profile', { profileId }))
    },
    [nextId, session],
  )

  const switchOutput = useCallback(
    (deviceId: string) => {
      session.send(makeMessage(nextId('m'), 'switch_output', { deviceId }))
    },
    [nextId, session],
  )

  return {
    setVolume,
    setMute,
    setNeutrafi,
    bypassHold,
    bypassRelease,
    switchProfile,
    switchOutput,
  }
}
