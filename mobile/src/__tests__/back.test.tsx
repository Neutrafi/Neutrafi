import { act } from 'react'
import { BackHandler } from 'react-native'
import { createRoot } from 'test-renderer'

import App from '../../App'

const mockApp = {
  phase: 'ready',
  showPair: false,
  pairing: false,
  checkQuestion: null as object | null,
  closePair: jest.fn(),
  tab: 'home',
  setTab: jest.fn(),
}

jest.mock('../state/AppState', () => ({
  AppStateProvider: ({ children }: { children: unknown }) => children,
  useApp: () => mockApp,
}))
jest.mock('react-native-safe-area-context', () => ({
  SafeAreaProvider: ({ children }: { children: unknown }) => children,
  SafeAreaView: ({ children }: { children: unknown }) => children,
}))
jest.mock('../components/TabBar', () => ({ TabBar: () => null }))
jest.mock('../screens/HomeScreen', () => ({ HomeScreen: () => null }))
jest.mock('../screens/CalibrateScreen', () => ({ CalibrateScreen: () => null }))
jest.mock('../screens/SettingsScreen', () => ({ SettingsScreen: () => null }))
jest.mock('../screens/PairScreen', () => ({ PairScreen: () => null }))

;(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true

/** Whether the app handles Back itself; if not, Android leaves the app. */
async function pressBack(state: Partial<typeof mockApp>) {
  Object.assign(mockApp, { phase: 'ready', showPair: false, checkQuestion: null, tab: 'home' })
  Object.assign(mockApp, state)
  const listen = jest.spyOn(BackHandler, 'addEventListener')
  const root = createRoot()
  // The app draws once its saved accent colour is read.
  await act(async () => root.render(<App />))
  const handled = listen.mock.lastCall?.[1]({} as never)
  act(() => root.unmount())
  return handled
}

describe('the Back button of Android', () => {
  beforeEach(() => jest.clearAllMocks())

  it('leads from the other tabs to Home', async () => {
    expect(await pressBack({ tab: 'calibrate' })).toBe(true)
    expect(await pressBack({ tab: 'settings' })).toBe(true)
    expect(mockApp.setTab.mock.calls).toEqual([['home'], ['home']])
  })

  it('closes the pairing screen over the tabs', async () => {
    expect(await pressBack({ showPair: true, tab: 'settings' })).toBe(true)
    expect(mockApp.closePair).toHaveBeenCalledTimes(1)
    expect(mockApp.setTab).not.toHaveBeenCalled()
  })

  it('leaves the app from Home, before the first pairing and during the check question', async () => {
    expect(await pressBack({})).toBe(false)
    expect(await pressBack({ phase: 'pair', tab: 'settings' })).toBe(false)
    expect(await pressBack({ showPair: true, checkQuestion: {} })).toBe(false)
    expect(mockApp.closePair).not.toHaveBeenCalled()
  })
})
