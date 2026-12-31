import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { DeviceReport } from './DeviceReport'
import type { AudioDevice } from '@/lib/outputsApi'
import { ApiError } from '@/lib/api'
import * as report from '@/lib/deviceReport'

vi.mock('@/lib/deviceReport')

const device: AudioDevice = {
  id: 'dev-a',
  name: 'Desk interface',
  kind: 'output',
  transport: 'usb',
  sampleRate: 48_000,
  volume: 'none',
  connected: true,
  channels: 2,
}
const file = { path: '/home/x/report.md', issueUrl: 'https://example.invalid/issue' }
const saveButton = () => screen.getByRole('button', { name: /^Save device report/ })
const issueButton = () => screen.queryByRole('button', { name: 'Report device on GitHub' })

describe('DeviceReport', () => {
  beforeEach(() => vi.resetAllMocks())

  it('says where the file is and then offers the issue form', async () => {
    vi.mocked(report.saveDeviceReport).mockResolvedValue(file)
    render(<DeviceReport device={device} />)
    expect(issueButton()).toBeNull()

    fireEvent.click(saveButton())
    expect(await screen.findByRole('status')).toHaveTextContent('Saved to /home/x/report.md.')
    expect(report.saveDeviceReport).toHaveBeenCalledWith('dev-a')

    fireEvent.click(issueButton()!)
    expect(report.openDeviceReportIssue).toHaveBeenCalledWith(file.issueUrl)
  })

  it('shows nothing after a cancelled Save panel and the reason after a failure', async () => {
    vi.mocked(report.saveDeviceReport).mockResolvedValueOnce(null)
    render(<DeviceReport device={device} />)
    fireEvent.click(saveButton())
    await vi.waitFor(() => expect(saveButton()).toBeEnabled())
    expect(screen.queryByRole('status')).toBeNull()

    vi.mocked(report.saveDeviceReport).mockRejectedValueOnce(
      new ApiError({ code: 'io', message: 'could not write the report: denied' }),
    )
    fireEvent.click(saveButton())
    expect(await screen.findByRole('alert')).toHaveTextContent('denied')
  })

  it('cannot save for a disconnected device', () => {
    render(<DeviceReport device={{ ...device, connected: false }} />)
    expect(saveButton()).toBeDisabled()
  })
})
