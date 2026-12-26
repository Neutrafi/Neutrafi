import { invoke } from '@tauri-apps/api/core'
import { expect, it, vi } from 'vitest'
import { hostPermissions } from './hostApi'
import { measureErrorCopy } from './measureApi'

vi.mock('./shell', () => ({ isTauri: true }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))

// The address of the real window has no `?platform=`.
it.each([
  ['windows', 'Settings › Privacy & security › Microphone, allow microphone access'],
  ['linux', 'Check in your sound settings'],
  ['macos', 'System Settings › Privacy & Security › Microphone, enable Neutrafi'],
])('on %s the app names that system for a blocked microphone', async (platform, text) => {
  vi.mocked(invoke).mockResolvedValue({ platform })
  await hostPermissions()
  expect(measureErrorCopy({ code: 'measure.permission' })).toContain(text)
})
