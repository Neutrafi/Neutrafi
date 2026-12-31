/**
 * "Save device report…". The desktop asks for the file with the native Save
 * panel; the browser preview takes the suggested path.
 */
import { save } from '@tauri-apps/plugin-dialog'
import { call, isTauri } from '@/lib/api'

export interface DeviceReportFile {
  path: string
  /** The prefilled GitHub form for this device. */
  issueUrl: string
}

/** Returns null when the person cancels the Save panel. */
export async function saveDeviceReport(deviceId: string): Promise<DeviceReportFile | null> {
  let { path } = await call<{ path: string }>('device_report_path')
  if (isTauri) {
    const chosen = await save({
      defaultPath: path,
      filters: [{ name: 'Neutrafi device report', extensions: ['md'] }],
    })
    if (!chosen) return null
    path = chosen
  }
  return call<DeviceReportFile>('device_report_export', { deviceId, path })
}

export const openDeviceReportIssue = (url: string) => call('host_open_url', { url })
