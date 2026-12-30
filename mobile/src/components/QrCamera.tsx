/**
 * The pairing camera on iOS: expo-camera, which uses Apple's own scanner.
 * Android has its own, open-source one in `QrCamera.android.tsx`.
 */
import { CameraView } from 'expo-camera'
import { StyleSheet } from 'react-native'

export { useCameraPermissions } from 'expo-camera'

export interface QrCameraProps {
  onScanned: (data: string) => void
  /** The camera could not be opened. */
  onError: () => void
}

export function QrCamera({ onScanned, onError }: QrCameraProps) {
  return (
    <CameraView
      style={StyleSheet.absoluteFill}
      facing="back"
      barcodeScannerSettings={{ barcodeTypes: ['qr'] }}
      onBarcodeScanned={({ data }) => onScanned(data)}
      onMountError={onError}
    />
  )
}
