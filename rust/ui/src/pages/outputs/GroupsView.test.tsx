import { render, screen, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { OutputsState, OutputRoute, AudioDevice } from '@/lib/outputsApi'
import { GroupsView } from './GroupsView'

const deviceA: AudioDevice = {
  id: 'dev-a',
  name: 'Desk DAC',
  kind: 'output',
  transport: 'usb',
  sampleRate: 96_000,
  volume: 'hardware',
  connected: true,
  channels: 2,
}

const deviceB: AudioDevice = {
  id: 'dev-b',
  name: 'Built-in Speakers',
  kind: 'output',
  transport: 'builtin',
  sampleRate: 48_000,
  volume: 'hardware',
  connected: true,
  channels: 2,
}

const routes: OutputRoute[] = [
  {
    id: 'route-a',
    name: 'Desk out',
    deviceId: 'dev-a',
    leftChannel: 1,
    rightChannel: 2,
    mode: 'stereo',
    trimDb: 0,
    balance: 0,
  },
  {
    id: 'route-b',
    name: 'Built-in out',
    deviceId: 'dev-b',
    leftChannel: 1,
    rightChannel: 2,
    mode: 'stereo',
    trimDb: 0,
    balance: 0,
  },
]

function state(): OutputsState {
  return {
    platform: 'mac',
    devices: [deviceA, deviceB],
    routes,
    groups: [
      {
        id: 'group-desk',
        name: 'Desk pair',
        sampleRate: 96_000,
        destinations: [
          { routeId: 'route-a', muted: false, trimDb: 0 },
          { routeId: 'route-b', muted: false, trimDb: 0 },
        ],
        playing: false,
        error: { rates: [96_000, 48_000] },
      },
    ],
    activeOutputId: 'dev-a',
    activeRouteId: 'route-a',
    comparePair: [],
    followSystemOutput: true,
    fallback: 'system',
    priority: [],
    returnWhenReappears: false,
    surveyActive: false,
    capabilities: {
      defaultOutput: true,
      sampleRateChange: true,
      volume: true,
      mute: true,
      groups: true,
      groupPlayback: true,
      notifications: true,
    },
  }
}

describe('GroupsView sample rate mismatch', () => {
  it('names the group and the actual rates that disagree', () => {
    render(<GroupsView state={state()} sound={() => null} onState={vi.fn()} onNotice={vi.fn()} />)
    const banner = within(screen.getByRole('article', { name: 'Desk pair' })).getByRole('alert')
    expect(banner).toHaveTextContent('Devices disagree on sample rate')
    expect(banner).toHaveTextContent('96.0 kHz')
    expect(banner).toHaveTextContent('48.0 kHz')
    expect(banner).not.toHaveTextContent('44.1 kHz')
  })

  it('asks for one sample rate on macOS only', () => {
    const show = (platform: OutputsState['platform']) =>
      render(
        <GroupsView
          state={{ ...state(), platform, groups: [] }}
          sound={() => null}
          onState={vi.fn()}
          onNotice={vi.fn()}
        />,
      )
    const mac = show('mac')
    expect(mac.container).toHaveTextContent('must share a sample rate')
    mac.unmount()
    for (const platform of ['linux', 'win'] as const) {
      const other = show(platform)
      expect(other.container).not.toHaveTextContent(/sample rate|shared clock/)
      other.unmount()
    }
  })
})

describe('GroupsView where groups do not exist', () => {
  it('says so once and offers nothing that cannot work', () => {
    const windows: OutputsState = {
      ...state(),
      platform: 'win',
      groups: [],
      capabilities: { ...state().capabilities!, groups: false, groupPlayback: false },
    }
    render(<GroupsView state={windows} sound={() => null} onState={vi.fn()} onNotice={vi.fn()} />)
    const notes = screen.getAllByRole('note')
    expect(notes).toHaveLength(1)
    expect(notes[0]).toHaveTextContent(
      'Groups need Windows 10 version 2004 (build 19041) or newer.',
    )
    expect(screen.queryByRole('button', { name: 'New group' })).not.toBeInTheDocument()
    expect(screen.queryByText('No groups')).not.toBeInTheDocument()
  })
})

describe('GroupsView on Windows', () => {
  it('says that sound for other outputs is heard on the group too', () => {
    const windows: OutputsState = { ...state(), platform: 'win' }
    render(<GroupsView state={windows} sound={() => null} onState={vi.fn()} onNotice={vi.fn()} />)
    expect(screen.getByRole('note')).toHaveTextContent(
      'an app that you send to another output is heard on the others too',
    )
  })
})

describe('GroupsView sound of a group', () => {
  const sound = (id: string) => <span>sound of {id}</span>

  it('is one for each of its outputs', () => {
    const shown = state()
    render(<GroupsView state={shown} sound={sound} onState={vi.fn()} onNotice={vi.fn()} />)
    for (const { routeId } of shown.groups[0].destinations) {
      const device = shown.routes.find((route) => route.id === routeId)!.deviceId
      expect(screen.getByText(`sound of ${device}`)).toBeInTheDocument()
    }
    expect(screen.queryByText(`sound of ${shown.groups[0].id}`)).not.toBeInTheDocument()
    expect(screen.getByText(/Each output plays its own sound/)).toBeInTheDocument()
  })
})
