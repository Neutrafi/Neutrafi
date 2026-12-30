/**
 * Updates inside the app. The desktop does the checking, downloading and
 * installing; a window only reads the state and passes on the clicks.
 */
import { call, subscribe } from './api'

const UPDATE_EVENT = 'update://changed'

export interface UpdateStatus {
  currentVersion: string
  /** Seconds since 1970. */
  checkedAt: number | null
  /** Why the last check failed. */
  error: string | null
  /** A version newer than this one. */
  available: string | null
  /** The notice on Home was put away for `available`. */
  dismissed: boolean
  /** This copy can replace itself. Otherwise the new version is downloaded by hand. */
  canInstall: boolean
  checking: boolean
  installing: { downloaded: number; total: number | null } | null
  installError: string | null
}

export const getUpdateStatus = () => call<UpdateStatus>('update_status')
export const checkForUpdates = () => call<UpdateStatus>('update_check')
export const dismissUpdate = () => call<UpdateStatus>('update_dismiss')
export const openReleasePage = () => call<void>('update_open_release')
export const installUpdate = () => call<UpdateStatus>('update_install')

export async function subscribeUpdates(
  onChange: (status: UpdateStatus) => void,
): Promise<() => void> {
  try {
    return await subscribe<UpdateStatus>(UPDATE_EVENT, onChange)
  } catch {
    return () => {}
  }
}
