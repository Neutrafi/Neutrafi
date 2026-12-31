/**
 * Host-level facts for Settings and onboarding: app info, OS permission
 * status, OS settings links and the installed-plugin scan. The browser
 * preview's simulated values live in mock/host.ts. `isHostSimulated()` is
 * true there so the UI can say so.
 */
import { call, isTauri } from './api'
import { setHostPlatform } from './platform'

export type PermissionState =
  'authorized' | 'denied' | 'restricted' | 'notDetermined' | 'unknown' | 'unsupported'

export interface HostInfo {
  version: string
  platform: string
  license: string
  sourceUrl: string
}

export interface HostPermissions {
  microphone: PermissionState
  systemAudio: PermissionState
  platform: string
  canOpenSettings: boolean
  liveCorrection: boolean
  roomMeasurement: boolean
  /** Whether Neutrafi can leave the audio path while it is off. */
  bitPerfect: boolean
}

/** Shown where Neutrafi cannot run here; the main switch says the same. */
export const SOUND_UNAVAILABLE = 'Neutrafi cannot change the sound on this system.'
/** Linux asks no microphone permission, so the row says so instead of offering a prompt. */
export const NO_MIC_PROMPT_LINUX =
  'Linux does not ask for microphone access. Room measurement can use it at any time.'
/** Linux has no system audio prompt: Neutrafi becomes the output apps play to. */
export const NO_SYSTEM_AUDIO_PROMPT_LINUX =
  'Linux does not ask for system audio access. Apps play to Neutrafi, which passes the sound on to your output.'
/** Windows keeps microphone access in its Privacy settings; no prompt is shown per app. */
export const WINDOWS_MIC_PRIVACY =
  'Windows microphone access is in Settings › Privacy & security › Microphone.'
/** Shown on Windows, the one system where Neutrafi cannot leave the audio path. */
export const BIT_PERFECT_UNAVAILABLE =
  'Not available on Windows: Neutrafi’s effect stays in the audio path. With Neutrafi off it applies no filter and no EQ, its limiter still holds peaks below −0.3 dB, and Windows still mixes the sound.'

export type PermissionPane = 'microphone' | 'systemAudio' | 'inputMonitoring' | 'accessibility'

type PluginFormat = 'AU' | 'VST3' | 'CLAP'

interface PluginInstall {
  format: PluginFormat
  path: string
  scope: 'user' | 'system'
}

export interface PluginStatus {
  platform: string
  installed: PluginInstall[]
  scannedPaths: string[]
}

/** True when the values come from the browser preview, not the OS. */
export const isHostSimulated = (): boolean => !isTauri

export const hostAppInfo = (): Promise<HostInfo> => call<HostInfo>('host_app_info')

/** The licence texts of every library in this build, or null in a copy built without them. */
export const licencesText = (): Promise<string | null> => call<string | null>('licences_text')

export async function hostPermissions(): Promise<HostPermissions> {
  const permissions = await call<HostPermissions>('host_permissions')
  if (isTauri) setHostPlatform(permissions.platform)
  return permissions
}

/** Ask the OS for microphone access (desktop: the real prompt). */
export async function hostRequestMicrophone(): Promise<PermissionState> {
  const result = await call<{ status: PermissionState }>('measure_request_permission')
  return result.status
}

/** `sound` opens the Windows Sound settings page. */
export async function hostOpenSystemSettings(pane: PermissionPane | 'sound'): Promise<void> {
  await call<void>('host_open_system_settings', { pane })
}

export async function hostOpenUrl(url: string): Promise<void> {
  await call<void>('host_open_url', { url })
}

export const hostPluginStatus = (): Promise<PluginStatus> =>
  call<PluginStatus>('host_plugin_status')

export function permissionLabel(state: PermissionState): string {
  switch (state) {
    case 'authorized':
      return 'Allowed'
    case 'denied':
      return 'Blocked'
    case 'restricted':
      return 'Restricted by your system'
    case 'notDetermined':
      return 'Not asked yet'
    case 'unsupported':
      return 'Not applicable on this system'
    default:
      return 'Not checked'
  }
}
