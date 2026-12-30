/**
 * Microphone permission for a real survey and its live locating, asked through
 * the system of each platform (`systemMic`). No audio leaves this function.
 */
import { logError, logEvent } from '../log/eventLog'
import { requestSystemMic } from './systemMic'

export async function ensureMicPermission(): Promise<boolean> {
  const granted = await requestMicPermission()
  void logEvent(
    granted ? 'info' : 'warn',
    granted ? 'mic.permission.granted' : 'mic.permission.denied',
  )
  return granted
}

async function requestMicPermission(): Promise<boolean> {
  void logEvent('info', 'mic.permission.asked')
  try {
    return await requestSystemMic()
  } catch (error) {
    void logError('mic.permission.failed', error)
    return false
  }
}
