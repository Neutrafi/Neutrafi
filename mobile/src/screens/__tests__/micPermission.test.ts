import { PermissionsAndroid } from 'react-native'
import { Camera } from 'expo-camera'

import * as android from '../../protocol/systemMic.android'
import { micPermissionLabel, readMicPermission } from '../micPermission'

describe('microphone permission label', () => {
  test('shows a checking state before the permission resolves', () => {
    expect(micPermissionLabel(null)).toEqual({ value: 'Checking…', allowed: false })
  })

  test('reports a granted microphone as allowed', () => {
    expect(micPermissionLabel({ granted: true, canAskAgain: false })).toEqual({
      value: 'Allowed',
      allowed: true,
    })
  })

  test('prompts on join while the permission can still be asked', () => {
    expect(micPermissionLabel({ granted: false, canAskAgain: true })).toEqual({
      value: 'Asked when you join',
      allowed: false,
    })
  })

  test('sends the user to Settings when the permission cannot be asked again', () => {
    expect(micPermissionLabel({ granted: false, canAskAgain: false })).toEqual({
      value: 'Off. Turn it on in Settings',
      allowed: false,
    })
  })
})

describe('readMicPermission reads the API that asked', () => {
  afterEach(() => {
    jest.restoreAllMocks()
  })

  test('Android reads PermissionsAndroid after a request', async () => {
    const check = jest.spyOn(PermissionsAndroid, 'check').mockResolvedValue(false)
    const camera = jest.spyOn(Camera, 'getMicrophonePermissionsAsync')
    await expect(android.readSystemMic()).resolves.toEqual({ granted: false, canAskAgain: true })
    expect(check).toHaveBeenCalled()
    expect(camera).not.toHaveBeenCalled()
  })

  test('Android asks with PermissionsAndroid', async () => {
    const request = jest
      .spyOn(PermissionsAndroid, 'request')
      .mockResolvedValue(PermissionsAndroid.RESULTS.GRANTED)
    await expect(android.requestSystemMic()).resolves.toBe(true)
    expect(request).toHaveBeenCalledWith(
      PermissionsAndroid.PERMISSIONS.RECORD_AUDIO,
      expect.objectContaining({ title: 'Microphone for room measurement' }),
    )
  })

  test('iOS reads the expo-camera microphone status', async () => {
    jest
      .spyOn(Camera, 'getMicrophonePermissionsAsync')
      .mockResolvedValue({ granted: true, canAskAgain: false } as never)
    await expect(readMicPermission()).resolves.toEqual({ granted: true, canAskAgain: false })
  })
})
