/** The pairing saved in the platform secure store: read after a restart, written after pairing. */
import * as SecureStore from 'expo-secure-store'

import { registerSecret } from '../log/eventLog'
import type { PairOptions, RemoteSession } from '../protocol/session'
import {
  DEMO_KEY,
  DESKTOP_KEY,
  HOST_KEY,
  PIN_KEY,
  PORT_KEY,
  SESSION_KEY,
  TOKEN_KEY,
} from './appStateTypes'

/**
 * The saved pairing as options for `connect`, or null when there is none. Throws
 * when the store cannot be read, which happens around a locked phone.
 */
export async function readStoredPairing(
  mode: RemoteSession['mode'],
): Promise<(PairOptions & { token: string }) | null> {
  const [token, session, host, port, pin, demo] = await Promise.all([
    SecureStore.getItemAsync(TOKEN_KEY),
    SecureStore.getItemAsync(SESSION_KEY),
    SecureStore.getItemAsync(HOST_KEY),
    SecureStore.getItemAsync(PORT_KEY),
    SecureStore.getItemAsync(PIN_KEY),
    SecureStore.getItemAsync(DEMO_KEY),
  ])
  for (const value of [token, session]) registerSecret(value)
  if (!token) return null
  const sessionToken = session ?? undefined
  // The demo desktop has no address and no certificate.
  if (mode === 'mock' || demo === '1' || (!host && !pin)) {
    return { demo: true, token, sessionToken }
  }
  if (!host || !pin) return null
  return {
    token,
    sessionToken,
    host,
    port: Number(port) > 0 ? Number(port) : undefined,
    fingerprint: pin,
  }
}

/** Delete the saved pairing. */
export async function forgetStoredPairing(): Promise<void> {
  try {
    await Promise.all(
      [TOKEN_KEY, SESSION_KEY, DESKTOP_KEY, HOST_KEY, PORT_KEY, PIN_KEY, DEMO_KEY].map((key) =>
        SecureStore.deleteItemAsync(key),
      ),
    )
  } catch {
    // Best effort.
  }
}

/** On this phone only: a backup on another phone would sign both in with one token, in turns. */
const save = (key: string, value: string) =>
  SecureStore.setItemAsync(key, value, {
    keychainAccessible: SecureStore.WHEN_UNLOCKED_THIS_DEVICE_ONLY,
  })

export async function rememberPairing(
  info: { desktopName: string; pairingToken?: string; sessionToken?: string },
  options: PairOptions,
): Promise<void> {
  try {
    if (info.pairingToken) await save(TOKEN_KEY, info.pairingToken)
    if (info.sessionToken) await save(SESSION_KEY, info.sessionToken)
    for (const value of [info.pairingToken, info.sessionToken]) registerSecret(value)
    await save(DESKTOP_KEY, info.desktopName)
    if (options.demo) {
      await save(DEMO_KEY, '1')
      await Promise.all([
        SecureStore.deleteItemAsync(HOST_KEY),
        SecureStore.deleteItemAsync(PORT_KEY),
        SecureStore.deleteItemAsync(PIN_KEY),
      ])
    } else {
      await SecureStore.deleteItemAsync(DEMO_KEY)
      if (options.host) await save(HOST_KEY, options.host)
      if (options.port) await save(PORT_KEY, String(options.port))
      if (options.fingerprint) {
        await save(PIN_KEY, options.fingerprint.toLowerCase())
      }
    }
  } catch {
    // The demo still works if the platform secure store is unavailable.
  }
}
