/**
 * The microphone permission on iOS, through expo-camera: it uses the same
 * AVAudioSession record permission that the native module later checks.
 * Android is in `systemMic.android.ts`.
 */
import { Camera, type PermissionResponse } from 'expo-camera'

export type MicReading = Pick<PermissionResponse, 'granted' | 'canAskAgain'>

export async function requestSystemMic(): Promise<boolean> {
  return (await Camera.requestMicrophonePermissionsAsync()).granted
}

export async function readSystemMic(): Promise<MicReading> {
  const status = await Camera.getMicrophonePermissionsAsync()
  return { granted: status.granted, canAskAgain: status.canAskAgain }
}
