/**
 * The updater in the browser preview. `?mockUpdate=` picks the case:
 * `available` (can install), `download` (cannot replace itself), `installing`,
 * `failed` (the install fails) or `offline` (the check fails).
 */
import pkg from '../../../package.json'
import type { UpdateStatus } from '../updatesApi'
import { emitMockUpdate } from './mockEvents'

const NEXT = '0.2.0'
const OFFLINE = 'Neutrafi could not reach GitHub. Check your internet connection.'
const FAILED = 'The download failed. Check your internet connection and try again.'

let current: UpdateStatus | null = null

const asked = () => new URLSearchParams(window.location.search).get('mockUpdate')

function status(): UpdateStatus {
  if (current) return current
  const scenario = asked()
  const found = ['available', 'download', 'installing', 'failed'].includes(scenario ?? '')
  current = {
    currentVersion: pkg.version,
    checkedAt: found ? Math.floor(Date.now() / 1000) : null,
    error: null,
    available: found ? NEXT : null,
    dismissed: false,
    canInstall: scenario !== 'download',
    checking: false,
    installing: scenario === 'installing' ? { downloaded: 4, total: 10 } : null,
    installError: null,
  }
  return current
}

function change(patch: Partial<UpdateStatus>): UpdateStatus {
  current = { ...status(), ...patch }
  emitMockUpdate(current)
  return current
}

/** Test hook: forget what was checked or put away. */
export function resetUpdatesMock(): void {
  current = null
}

export const updateCommands: Record<string, () => unknown> = {
  update_status: status,
  update_check: () =>
    change({
      checkedAt: Math.floor(Date.now() / 1000),
      error: asked() === 'offline' ? OFFLINE : null,
      installError: null,
    }),
  update_dismiss: () => change({ dismissed: true }),
  update_open_release: () => {
    const { available } = status()
    const page = available ? `tag/v${available}` : 'latest'
    window.open(`https://github.com/Neutrafi/Neutrafi/releases/${page}`, '_blank', 'noopener')
  },
  update_install: () => {
    change({ installing: { downloaded: 10, total: 10 }, installError: null })
    if (asked() === 'failed') return change({ installing: null, installError: FAILED })
    // The desktop restarts as the new version.
    return change({ installing: null, available: null, currentVersion: NEXT })
  },
}
