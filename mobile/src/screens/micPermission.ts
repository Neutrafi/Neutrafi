import { readSystemMic, type MicReading } from '../protocol/systemMic'

export type { MicReading }

export interface MicPermissionLabel {
  value: string
  allowed: boolean
}

/** Text for the Microphone permission row on the Calibrate screen. */
export function micPermissionLabel(permission: MicReading | null): MicPermissionLabel {
  if (permission === null) return { value: 'Checking…', allowed: false }
  if (permission.granted) return { value: 'Allowed', allowed: true }
  if (permission.canAskAgain) return { value: 'Asked when you join', allowed: false }
  return { value: 'Off. Turn it on in Settings', allowed: false }
}

/**
 * Reads the microphone status from the API that asked for it on this platform,
 * so the row matches what the request changed.
 */
export const readMicPermission: () => Promise<MicReading> = readSystemMic
