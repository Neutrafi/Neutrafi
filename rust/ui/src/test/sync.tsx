import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { act } from 'react'
import { vi } from 'vitest'
import App from '@/App'
import { closeSyncDialog, putOffStep } from '@/components/sync/syncUi'
import {
  endMockSyncStep,
  mockInvoke,
  resetMockBackend,
  resetSyncMock,
  setMockSync,
  setMockSyncWait,
} from '@/lib/mock'
import { transport } from '@/lib/transport'

type StateName = Parameters<typeof setMockSync>[0]
type Commands = ReturnType<typeof watchCommands>

/** Sees every command of the page, and lets one fail, answer otherwise or wait. */
function watchCommands() {
  const instead = new Map<string, () => Promise<unknown>>()
  const spy = vi
    .spyOn(transport, 'invoke')
    .mockImplementation(async <T,>(command: string, args?: Record<string, unknown>) => {
      const other = instead.get(command)
      instead.delete(command)
      return other ? ((await other()) as T) : mockInvoke<T>(command, args)
    })
  return {
    /** The arguments of each call of this command. */
    calls: (command: string) =>
      spy.mock.calls.filter(([name]) => name === command).map(([, args]) => args),
    fail: (command: string, message: string, code = 'error') =>
      instead.set(command, () => Promise.reject({ code, message })),
    answer: (command: string, value: unknown) => instead.set(command, async () => value),
    /** The command waits until the returned function is called. */
    hold: (command: string) => {
      let release: () => void = () => {}
      const held = new Promise<void>((resolve) => (release = resolve))
      instead.set(command, () => held)
      return release
    },
  }
}

/** The whole app in one state of sync. Steps of the server and of other computers take 20 ms. */
export function openApp(state: StateName, prepare?: (commands: Commands) => void) {
  setMockSync(state)
  setMockSyncWait(20)
  const commands = watchCommands()
  prepare?.(commands)
  render(<App />)
  return { user: userEvent.setup(), commands }
}

/** Steps wait for the returned function, so a page of one step stays until the test has seen it. */
export function holdSteps() {
  setMockSyncWait(60_000)
  return () => act(endMockSyncStep)
}

export async function openSyncSettings(state: StateName, prepare?: (commands: Commands) => void) {
  const app = openApp(state, prepare)
  await app.user.click(await screen.findByRole('tab', { name: 'Settings' }))
  await app.user.click(await screen.findByRole('button', { name: 'Sync' }))
  return app
}

export function resetSync(): void {
  vi.restoreAllMocks()
  window.localStorage.clear()
  resetMockBackend()
  resetSyncMock()
  closeSyncDialog()
  putOffStep(null)
}
