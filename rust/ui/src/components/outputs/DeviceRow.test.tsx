import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { DeviceRow } from './DeviceRow'
import type { AudioDevice } from '@/lib/outputsApi'

function device(volumeLevel: number): AudioDevice {
  return {
    id: 'dev-a',
    name: 'Main Output',
    kind: 'output',
    transport: 'usb',
    sampleRate: 48_000,
    volume: 'hardware',
    connected: true,
    channels: 2,
    volumeLevel,
    volumeWritable: true,
    muteWritable: true,
    muted: false,
    sampleRates: [48_000],
    defaultOutput: true,
    capabilities: { volume: true, mute: true, sampleRate: true, defaultOutput: true },
  }
}

const noProps = {
  selected: true,
  platform: 'mac' as const,
  surveyActive: false,
  onUse: () => {},
  onSampleRate: () => {},
  onVolumeInput: () => {},
  onVolumeSettled: () => {},
  onMuteChange: () => {},
  onState: () => {},
  onNotice: () => {},
}

function renderRow(level: number) {
  const onVolumeInput = vi.fn()
  const onVolumeSettled = vi.fn()
  const props = {
    selected: true,
    platform: 'mac' as const,
    surveyActive: false,
    onUse: vi.fn(),
    onSampleRate: vi.fn(),
    onVolumeInput,
    onVolumeSettled,
    onMuteChange: vi.fn(),
    onState: vi.fn(),
    onNotice: vi.fn(),
  }
  const view = render(
    <ul>
      <DeviceRow device={device(level)} {...props} />
    </ul>,
  )
  return {
    ...view,
    onVolumeInput,
    onVolumeSettled,
    rerenderWithLevel(next: number) {
      view.rerender(
        <ul>
          <DeviceRow device={device(next)} {...props} />
        </ul>,
      )
    },
  }
}

describe('DeviceRow volume drag', () => {
  it('keeps the optimistic value when a stale device refresh lands mid-drag', async () => {
    const row = renderRow(0.5)
    const slider = screen.getByRole('slider', { name: 'Main Output volume' }) as HTMLInputElement
    expect(slider.value).toBe('50')

    fireEvent.pointerDown(slider)
    fireEvent.change(slider, { target: { value: '70' } })
    expect(slider.value).toBe('70')

    // A `device://changed` refresh reports the previous hardware level.
    row.rerenderWithLevel(0.2)
    expect(slider.value).toBe('70')

    fireEvent.pointerUp(slider)
    expect(row.onVolumeSettled).toHaveBeenCalledTimes(1)
    await waitFor(() => expect(row.onVolumeInput).toHaveBeenCalledWith(70))
  })

  it('adopts the refreshed level after the drag settles', () => {
    const row = renderRow(0.5)
    const slider = screen.getByRole('slider', { name: 'Main Output volume' }) as HTMLInputElement
    fireEvent.pointerDown(slider)
    fireEvent.change(slider, { target: { value: '70' } })
    fireEvent.pointerUp(slider)

    row.rerenderWithLevel(0.7)
    expect(slider.value).toBe('70')
    expect(row.onVolumeSettled).toHaveBeenCalled()
  })
})

describe('DeviceRow without a volume of its own', () => {
  it('shows no level instead of 100 %', () => {
    const props = {
      selected: true,
      platform: 'mac' as const,
      surveyActive: false,
      onUse: vi.fn(),
      onProfileChange: vi.fn(),
      onSampleRate: vi.fn(),
      onVolumeInput: vi.fn(),
      onVolumeSettled: vi.fn(),
      onMuteChange: vi.fn(),
      onState: vi.fn(),
      onNotice: vi.fn(),
    }
    const hdmi = { ...device(0), volume: 'none' as const, volumeLevel: null, volumeWritable: false }
    render(
      <ul>
        <DeviceRow device={hdmi} {...props} />
      </ul>,
    )
    expect(screen.queryByText('100%')).not.toBeInTheDocument()
    expect(screen.getByText('–')).toBeInTheDocument()
    expect(screen.getByRole('slider', { name: 'Main Output volume' })).toBeDisabled()
  })
})

describe('DeviceRow sample rate', () => {
  it('disables the rate button up front and says why', () => {
    const reason =
      'This output is not an ALSA device. PipeWire chooses its rate and format, so Neutrafi cannot write them.'
    const base = device(0.5)
    render(
      <ul>
        <DeviceRow
          device={{
            ...base,
            sampleRateReason: reason,
            capabilities: { volume: true, mute: true, sampleRate: false, defaultOutput: true },
          }}
          selected
          platform="linux"
          surveyActive={false}
          onUse={vi.fn()}
          onSampleRate={vi.fn()}
          onVolumeInput={vi.fn()}
          onVolumeSettled={vi.fn()}
          onMuteChange={vi.fn()}
          onState={vi.fn()}
          onNotice={vi.fn()}
        />
      </ul>,
    )
    const button = screen.getByRole('button', { name: /Change sample rate for Main Output/ })
    expect(button).toBeDisabled()
    expect(button).toHaveAttribute('title', reason)
    expect(screen.getAllByText(reason).length).toBeGreaterThan(0)
  })
})

describe('DeviceRow volume reason', () => {
  it('says why the own volume is not used, also while the slider works', () => {
    const reason = 'Another app holds this output’s volume control.'
    render(
      <ul>
        <DeviceRow
          device={{ ...device(0.5), volume: 'system', volumeWritable: true, volumeReason: reason }}
          selected
          platform="linux"
          surveyActive={false}
          onUse={vi.fn()}
          onSampleRate={vi.fn()}
          onVolumeInput={vi.fn()}
          onVolumeSettled={vi.fn()}
          onMuteChange={vi.fn()}
          onState={vi.fn()}
          onNotice={vi.fn()}
        />
      </ul>,
    )
    expect(screen.getByRole('slider', { name: 'Main Output volume' })).toBeEnabled()
    expect(screen.getByText(reason)).toBeInTheDocument()
  })
})

describe('DeviceRow device report', () => {
  it('is offered for a USB device and for no other', () => {
    const { rerender } = renderRow(0.5)
    expect(screen.getByRole('button', { name: /^Save device report/ })).toBeInTheDocument()
    rerender(
      <ul>
        <DeviceRow device={{ ...device(0.5), transport: 'bluetooth' }} {...noProps} />
      </ul>,
    )
    expect(screen.queryByRole('button', { name: /^Save device report/ })).toBeNull()
  })
})

describe('DeviceRow volume label', () => {
  it('calls the software volume of Windows by its name', () => {
    const row = (platform: 'win' | 'linux') => (
      <ul>
        <DeviceRow
          device={{ ...device(0.5), volume: 'system' }}
          selected
          platform={platform}
          surveyActive={false}
          onUse={vi.fn()}
          onSampleRate={vi.fn()}
          onVolumeInput={vi.fn()}
          onVolumeSettled={vi.fn()}
          onMuteChange={vi.fn()}
          onState={vi.fn()}
          onNotice={vi.fn()}
        />
      </ul>
    )
    const view = render(row('win'))
    expect(screen.getByText(/Windows software volume/)).toBeInTheDocument()
    view.rerender(row('linux'))
    expect(screen.getByText(/System volume/)).toBeInTheDocument()
  })
})
