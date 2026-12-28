import { act, fireEvent, render, screen, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AppLevel, AppsState } from '@/lib/appsApi'
import { getConfig } from '@/lib/configApi'
import { STEPPED_ASIDE_REASON } from '@/lib/appsAccess'
import { AppsPage } from './AppsPage'

vi.mock('@/lib/appsApi', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/appsApi')>()
  return {
    ...actual,
    getAppsState: vi.fn(),
    subscribeAppsChanges: vi.fn(),
    setAppLevel: vi.fn(),
    setAppMuted: vi.fn(),
    setDuckLevel: vi.fn(),
    setDuckingEnabled: vi.fn(),
    pinApp: vi.fn(),
    unpinApp: vi.fn(),
    hideApp: vi.fn(),
    unhideApp: vi.fn(),
    removeApp: vi.fn(),
  }
})

import * as appsApi from '@/lib/appsApi'

const chrome: AppLevel = {
  id: 'com.google.Chrome',
  name: 'Chrome',
  identifier: 'com.google.Chrome',
  initial: 'C',
  color: '#2F4A63',
  level: 80,
  muted: false,
  status: 'active',
  activity: 0,
  playing: true,
  pinned: false,
  changed: true,
}

const slack: AppLevel = {
  id: 'slack.exe',
  name: 'Slack',
  identifier: 'slack.exe',
  initial: 'S',
  color: '#4A2733',
  level: 40,
  muted: false,
  status: 'waiting',
  activity: 0,
  playing: false,
  pinned: true,
  changed: true,
}

let appsChanged: () => void = () => {}

/** What the desktop does when an app starts, stops or changes. */
async function changeApps() {
  await act(async () => appsChanged())
}

function setVisibility(value: DocumentVisibilityState) {
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => value })
  document.dispatchEvent(new Event('visibilitychange'))
}

function state(
  platform: AppsState['platform'],
  apps: AppLevel[],
  systemMixer: boolean,
  maxLevel: number,
): AppsState {
  return {
    platform,
    processingEnabled: true,
    duckingEnabled: true,
    duckLevel: 35,
    apps,
    hiddenApps: [],
    exclusions: [],
    capabilities: {
      perAppVolume: true,
      perAppMute: true,
      listProcesses: true,
      exclusions: false,
      exclusionsApplied: false,
      ducking: false,
      activityMeter: false,
      systemMixer,
      maxLevel,
      detail: null,
    },
  }
}

describe('AppsPage live reload and system mixer rows', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(appsApi.subscribeAppsChanges).mockImplementation(async (onChange) => {
      appsChanged = onChange
      return () => {}
    })
  })

  afterEach(() => {
    setVisibility('visible')
  })

  it('shows an app as soon as it plays and asks for nothing in between', async () => {
    vi.useFakeTimers()
    vi.mocked(appsApi.getAppsState).mockResolvedValue(state('mac', [], false, 200))
    render(<AppsPage />)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(60_000)
    })
    vi.useRealTimers()
    expect(appsApi.getAppsState).toHaveBeenCalledTimes(1)
    vi.mocked(appsApi.getAppsState).mockResolvedValue(state('mac', [chrome], false, 200))
    await changeApps()
    expect(screen.getByRole('slider', { name: 'Chrome level' })).toBeInTheDocument()
  })

  it('waits with a change until a hidden window shows again', async () => {
    vi.mocked(appsApi.getAppsState).mockResolvedValue(state('mac', [], false, 200))
    render(<AppsPage />)
    await screen.findByText('0 apps')
    setVisibility('hidden')
    await changeApps()
    await changeApps()
    expect(appsApi.getAppsState).toHaveBeenCalledTimes(1)
    vi.mocked(appsApi.getAppsState).mockResolvedValue(state('mac', [chrome], false, 200))
    await act(async () => setVisibility('visible'))
    expect(screen.getByRole('slider', { name: 'Chrome level' })).toBeInTheDocument()
    expect(appsApi.getAppsState).toHaveBeenCalledTimes(2)
  })

  it('reads once more after changes during a read, not once for each', async () => {
    let answer: (next: AppsState) => void = () => {}
    vi.mocked(appsApi.getAppsState).mockImplementation(
      () => new Promise((resolve) => (answer = resolve)),
    )
    render(<AppsPage />)
    await changeApps()
    await changeApps()
    expect(appsApi.getAppsState).toHaveBeenCalledTimes(1)
    await act(async () => answer(state('mac', [], false, 200)))
    expect(appsApi.getAppsState).toHaveBeenCalledTimes(2)
    await act(async () => answer(state('mac', [chrome], false, 200)))
    expect(screen.getByRole('slider', { name: 'Chrome level' })).toBeInTheDocument()
    expect(appsApi.getAppsState).toHaveBeenCalledTimes(2)
  })

  it('keeps a dragged slider where the user left it through a reload', async () => {
    const snapshot = state('mac', [chrome], false, 200)
    vi.mocked(appsApi.getAppsState).mockResolvedValue(snapshot)
    vi.mocked(appsApi.setAppLevel).mockResolvedValue(snapshot)
    render(<AppsPage />)
    const slider = await screen.findByRole('slider', { name: 'Chrome level' })
    expect(slider).toHaveValue('80')
    fireEvent.change(slider, { target: { value: '40' } })
    expect(slider).toHaveValue('40')
    await changeApps()
    expect(slider).toHaveValue('40')
  })

  it('disables controls for a listed app that does not play on a system mixer', async () => {
    vi.mocked(appsApi.getAppsState).mockResolvedValue(state('win', [chrome, slack], true, 100))
    render(<AppsPage />)
    expect(await screen.findByRole('slider', { name: 'Slack level' })).toBeDisabled()
    expect(screen.getByRole('slider', { name: 'Slack level' })).toHaveValue('40')
    expect(screen.getByRole('button', { name: 'Mute Slack' })).toBeDisabled()
    expect(screen.getByRole('slider', { name: 'Chrome level' })).not.toBeDisabled()
    // Ducking exists on macOS only: the saved choice must not look switched on.
    const ducking = screen.getByRole('region', { name: 'Ducking' })
    expect(ducking).toHaveTextContent('Neutrafi can lower other apps on macOS 14.4 or newer only.')
    expect(within(ducking).getByRole('switch', { name: 'Duck other apps' })).not.toBeChecked()
    expect(screen.queryByText(/Apps you exclude/)).not.toBeInTheDocument()
  })

  it('makes an app count as a call app where ducking exists', async () => {
    const mac = state('mac', [chrome], false, 200)
    const withDucking = { ...mac, capabilities: { ...mac.capabilities!, ducking: true } }
    vi.mocked(appsApi.getAppsState).mockResolvedValue(withDucking)
    render(<AppsPage />)
    const openMenu = async () =>
      fireEvent.click(await screen.findByRole('button', { name: 'More actions for Chrome' }))
    const callApps = async () => (await getConfig()).config.apps.talk_apps
    const before = await callApps()

    await openMenu()
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Count as a call app' }))
    expect(await screen.findByText('Chrome now counts as a call app.')).toBeInTheDocument()
    expect(await callApps()).toEqual([...before, 'com.google.Chrome'])

    await openMenu()
    fireEvent.click(screen.getByRole('menuitem', { name: 'Stop counting as a call app' }))
    expect(await screen.findByText('Chrome no longer counts as a call app.')).toBeInTheDocument()
    expect(await callApps()).toEqual(before)
  })

  it('offers no call app where ducking does not exist', async () => {
    vi.mocked(appsApi.getAppsState).mockResolvedValue(state('win', [chrome], true, 100))
    render(<AppsPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'More actions for Chrome' }))
    expect(screen.getByRole('menuitem', { name: 'Pin to the list' })).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: /call app/ })).not.toBeInTheDocument()
  })

  it('shows only the error and Retry while the apps cannot be read', async () => {
    vi.mocked(appsApi.getAppsState).mockRejectedValue(new Error('The sound server is down.'))
    render(<AppsPage />)
    expect(await screen.findByRole('alert')).toHaveTextContent('The sound server is down.')
    expect(screen.queryByText('Loading…')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Add app' })).not.toBeInTheDocument()
    expect(screen.queryByText(/Core Audio/)).not.toBeInTheDocument()

    vi.mocked(appsApi.getAppsState).mockResolvedValue(state('mac', [chrome], false, 200))
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    expect(await screen.findByRole('slider', { name: 'Chrome level' })).toBeInTheDocument()
  })

  it('shows why the running-app list could not refresh inside the picker', async () => {
    const snapshot = state('mac', [chrome], false, 200)
    vi.mocked(appsApi.getAppsState).mockResolvedValue(snapshot)
    render(<AppsPage />)
    // Add app is enabled before the first load runs: wait for it, or the load takes the error.
    await screen.findByText('1 app')
    const add = screen.getAllByRole('button', { name: 'Add app' })[0]
    // Set just before the click: the picker reads at once, before the page's 2 s refresh.
    vi.mocked(appsApi.getAppsState).mockRejectedValueOnce(new Error('apps service stopped'))
    fireEvent.click(add)

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not refresh the running apps: apps service stopped',
    )
  })

  it('pauses app controls with one note while Neutrafi is out of the audio path', async () => {
    vi.mocked(appsApi.getAppsState).mockResolvedValue({
      ...state('mac', [chrome], false, 100),
      steppedAside: true,
    })
    render(<AppsPage />)
    const notes = await screen.findAllByRole('note')
    const pausedNotes = notes.filter((note) =>
      /App controls are paused/.test(note.textContent ?? ''),
    )
    expect(pausedNotes).toHaveLength(1)
    expect(pausedNotes[0]).toHaveTextContent('Turn Neutrafi on to use them.')
    expect(screen.getByRole('slider', { name: 'Chrome level' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Add app' })).toBeDisabled()
  })

  it('pauses the Exclusions controls with the same reason while Neutrafi is out of the path', async () => {
    vi.mocked(appsApi.getAppsState).mockResolvedValue({
      ...state('mac', [chrome], false, 100),
      steppedAside: true,
      exclusions: [{ id: 'reaper', name: 'REAPER', identifier: 'com.cockos.reaper' }],
    })
    render(<AppsPage />)
    fireEvent.click(await screen.findByRole('button', { name: 'Exclusions' }))
    expect(screen.getByRole('button', { name: 'Exclude' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Exclude' })).toHaveAttribute(
      'title',
      STEPPED_ASIDE_REASON,
    )
    expect(screen.getByRole('button', { name: 'Logic Pro' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Remove REAPER exclusion' })).toBeDisabled()
    expect(
      screen
        .getAllByRole('note')
        .filter((note) => /App controls are paused/.test(note.textContent ?? '')),
    ).toHaveLength(1)
  })

  it('shows no stepped-aside note when Neutrafi is in the path', async () => {
    vi.mocked(appsApi.getAppsState).mockResolvedValue(state('mac', [chrome], false, 100))
    render(<AppsPage />)
    expect(await screen.findByRole('slider', { name: 'Chrome level' })).not.toBeDisabled()
    expect(screen.queryByText(/out of the audio path/)).not.toBeInTheDocument()
  })
})
