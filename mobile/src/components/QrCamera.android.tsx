/**
 * The pairing camera on Android: the scan view of the local native module, which
 * uses CameraX and ZXing. No Google service is in the app.
 */
import { requireNativeView } from 'expo'
import { useCallback, useEffect, useState } from 'react'
import { PermissionsAndroid, StyleSheet, type NativeSyntheticEvent } from 'react-native'

import type { QrCameraProps } from './QrCamera'

interface CameraPermission {
  granted: boolean
  canAskAgain: boolean
}

const CAMERA = PermissionsAndroid.PERMISSIONS.CAMERA

/**
 * The camera permission, shaped like expo-camera's hook. Android tells that a
 * permission is blocked only in the answer to a request, so until then it counts
 * as one that can be asked.
 */
export function useCameraPermissions(): [CameraPermission | null, () => Promise<CameraPermission>] {
  const [permission, setPermission] = useState<CameraPermission | null>(null)

  useEffect(() => {
    void PermissionsAndroid.check(CAMERA).then((granted) =>
      setPermission((now) => now ?? { granted, canAskAgain: true }),
    )
  }, [])

  const request = useCallback(async () => {
    let next: CameraPermission
    try {
      const result = await PermissionsAndroid.request(CAMERA)
      next = {
        granted: result === PermissionsAndroid.RESULTS.GRANTED,
        canAskAgain: result !== PermissionsAndroid.RESULTS.NEVER_ASK_AGAIN,
      }
    } catch {
      next = { granted: false, canAskAgain: true }
    }
    setPermission(next)
    return next
  }, [])

  return [permission, request]
}

interface NativeScanProps {
  style: object
  onScanned: (event: NativeSyntheticEvent<{ data: string }>) => void
  onCameraError: () => void
}

const NativeScanView = requireNativeView<NativeScanProps>('NeutrafiPinnedWs', 'QrScanView')

export function QrCamera({ onScanned, onError }: QrCameraProps) {
  return (
    <NativeScanView
      style={StyleSheet.absoluteFill}
      onScanned={({ nativeEvent }) => onScanned(nativeEvent.data)}
      onCameraError={onError}
    />
  )
}
