import { act } from 'react'
import { PermissionsAndroid } from 'react-native'
import { createRoot } from 'test-renderer'

import { useCameraPermissions } from '../QrCamera.android'

;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

jest.mock('expo', () => ({ requireNativeView: () => () => null }))

async function mount() {
  const hook: { current?: ReturnType<typeof useCameraPermissions> } = {}
  function Probe() {
    hook.current = useCameraPermissions()
    return null
  }
  await act(async () => {
    createRoot().render(<Probe />)
  })
  return hook
}

describe('the Android camera permission', () => {
  beforeEach(() => {
    jest.spyOn(PermissionsAndroid, 'check').mockResolvedValue(false)
  })
  afterEach(() => {
    jest.restoreAllMocks()
  })

  test.each([
    [PermissionsAndroid.RESULTS.GRANTED, { granted: true, canAskAgain: true }],
    [PermissionsAndroid.RESULTS.DENIED, { granted: false, canAskAgain: true }],
    [PermissionsAndroid.RESULTS.NEVER_ASK_AGAIN, { granted: false, canAskAgain: false }],
  ])('a request answered %s', async (answer, expected) => {
    jest.spyOn(PermissionsAndroid, 'request').mockResolvedValue(answer)
    const hook = await mount()
    expect(hook.current?.[0]).toEqual({ granted: false, canAskAgain: true })
    await act(async () => {
      await expect(hook.current?.[1]()).resolves.toEqual(expected)
    })
    expect(hook.current?.[0]).toEqual(expected)
  })

  test('a failed request counts as denied', async () => {
    jest.spyOn(PermissionsAndroid, 'request').mockRejectedValue(new Error('no activity'))
    const hook = await mount()
    await act(async () => {
      await expect(hook.current?.[1]()).resolves.toEqual({ granted: false, canAskAgain: true })
    })
  })
})
