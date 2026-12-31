/** The microphone permission on Android, through React Native. */
import { PermissionsAndroid } from 'react-native'

import type { MicReading } from './systemMic'

const MIC = PermissionsAndroid.PERMISSIONS.RECORD_AUDIO

export async function requestSystemMic(): Promise<boolean> {
  const result = await PermissionsAndroid.request(MIC, {
    title: 'Microphone for room measurement',
    message:
      'Neutrafi Remote uses the phone microphone while you join a room measurement, for spots and live locating.',
    // No second button: React Native asks the system whichever one is tapped.
    buttonPositive: 'Continue',
  })
  return result === PermissionsAndroid.RESULTS.GRANTED
}

export async function readSystemMic(): Promise<MicReading> {
  return { granted: await PermissionsAndroid.check(MIC), canAskAgain: true }
}
