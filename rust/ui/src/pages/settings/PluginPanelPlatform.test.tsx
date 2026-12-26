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
  ['windows', ['CLAP']],
  ['linux', ['CLAP']],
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
