import { useSyncExternalStore } from 'react'
import { backupOpen, backupOpenDropped } from '@/lib/syncApi'
import type { BackupPreview, OutputOffer, SyncPhase } from '@/lib/syncApi'
import { backupProblem } from '@/lib/sync'

/**
 * Which dialog of sync is open. Settings, first launch, the notices and a dropped
 * file open the same ones, so SyncHost shows them over every page.
 */
export type SyncDialog =
  | { kind: 'server' }
  | { kind: 'recovery_key'; first: boolean }
  | { kind: 'start_new' }
  | { kind: 'outputs'; offers: OutputOffer[]; noticeId?: string }
  | { kind: 'restore'; preview: BackupPreview }
  | { kind: 'restore_problem'; problem: string }
  | { kind: 'not_mine'; computerId: string }

interface SyncUi {
  dialog: SyncDialog | null
  /** The unfinished step that was closed to go on later. */
  putOff: SyncPhase['kind'] | null
  /** The step on screen stays while its button works, though the phase went on. */
  held: SyncPhase | null
  /** Questions that were closed without an answer. A notice on Home keeps them. */
  postponed: string[]
}

let ui: SyncUi = { dialog: null, putOff: null, held: null, postponed: [] }
const listeners = new Set<() => void>()

function set(patch: Partial<SyncUi>): void {
  ui = { ...ui, ...patch }
  listeners.forEach((listener) => listener())
}

export const openSyncDialog = (dialog: SyncDialog) => set({ dialog })
export const closeSyncDialog = () => set({ dialog: null })
export const putOffStep = (putOff: SyncUi['putOff']) => set({ putOff })
export const holdStep = (held: SyncPhase | null) => set({ held })
export const postponeQuestion = (id: string) => set({ postponed: [...ui.postponed, id] })
export const askAgain = (id: string) =>
  set({ postponed: ui.postponed.filter((other) => other !== id) })

export const useSyncUi = (): SyncUi =>
  useSyncExternalStore(
    (listener) => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    () => ui,
  )

/** `MAX_FILE_BYTES` in rust/crates/nf-sync/src/backup.rs. The app refuses more than this too. */
const MAX_BACKUP_BYTES = 16 * 1024 * 1024

/** Opens a backup file, from the file dialog or dropped on the window, and shows what is in it. */
export async function openBackup(dropped?: File): Promise<void> {
  try {
    if (dropped && dropped.size > MAX_BACKUP_BYTES) {
      openSyncDialog({ kind: 'restore_problem', problem: 'This file is too large for a backup.' })
      return
    }
    const preview = dropped
      ? await backupOpenDropped(dropped.name, new Uint8Array(await dropped.arrayBuffer()))
      : await backupOpen()
    if (preview) openSyncDialog({ kind: 'restore', preview })
  } catch (error) {
    openSyncDialog({ kind: 'restore_problem', problem: backupProblem(error) })
  }
}
