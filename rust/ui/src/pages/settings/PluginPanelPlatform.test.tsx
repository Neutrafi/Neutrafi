import { render, screen } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import * as host from '@/lib/hostApi'
import { PluginPanel } from './PluginPanel'

vi.mock('@/lib/hostApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/hostApi')>()),
  hostPluginStatus: vi.fn(),
  isHostSimulated: () => false,
}))

it.each([
  ['macos', ['AU', 'VST3', 'CLAP']],
  ['windows', ['VST3', 'CLAP']],
  ['linux', ['VST3', 'CLAP']],
])('on %s lists only the plugin formats that exist there', async (platform, formats) => {
  vi.mocked(host.hostPluginStatus).mockResolvedValue({ platform, installed: [], scannedPaths: [] })
  render(<PluginPanel />)
  await screen.findByTestId('plugin-format-CLAP')
  const shown = screen.getAllByTestId(/^plugin-format-/)
  expect(shown.map((row) => row.dataset.testid)).toEqual(
    formats.map((format) => `plugin-format-${format}`),
  )
  // There is no release to install it from.
  expect(screen.getByText(/No Neutrafi plugin was found/)).not.toHaveTextContent('release')
})

type Install = host.PluginStatus['installed'][number]
const install = (format: 'VST3' | 'CLAP'): Install => ({
  format,
  path: `/x/Neutrafi Monitor Correction.${format.toLowerCase()}`,
  scope: 'user',
})
const VST3 = install('VST3')
const CLAP = install('CLAP')

it.each([
  ['windows', [VST3], true],
  ['linux', [VST3], true],
  ['linux', [VST3, CLAP], false],
  // The macOS VST3 holds its own copy of the CLAP.
  ['macos', [VST3], false],
])('on %s with %o says when the VST3 misses the CLAP', async (platform, installed, warns) => {
  vi.mocked(host.hostPluginStatus).mockResolvedValue({ platform, installed, scannedPaths: [] })
  render(<PluginPanel />)
  await screen.findByTestId('plugin-format-VST3')
  expect(screen.queryByText(/needs the CLAP plugin/) !== null).toBe(warns)
})
