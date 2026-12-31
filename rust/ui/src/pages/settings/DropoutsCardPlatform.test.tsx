import { render, screen } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import * as diag from '@/lib/diagnosticsApi'
import { DropoutsCard } from './DropoutsCard'

vi.mock('@/lib/diagnosticsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/diagnosticsApi')>()),
  diagnosticsDropouts: vi.fn(),
}))

function counting(counted: Partial<diag.DropoutCount>) {
  vi.mocked(diag.diagnosticsDropouts).mockResolvedValue({
    available: true,
    launchedAt: '2026-12-19T10:00:00Z',
    counts: {
      overloads: null,
      underruns: null,
      lateBlocks: null,
      refusedBlocks: null,
      panics: 0,
      ...counted,
    },
  })
}

it('explains and shows overloads where Core Audio counts them', async () => {
  counting({ overloads: 0, underruns: 0 })
  render(<DropoutsCard />)
  expect(await screen.findByTestId('dropouts-overloads')).toHaveTextContent('0')
  expect(screen.getByText(/Core Audio missed a processing deadline/)).toBeInTheDocument()
})

it('shows no overload count where nothing counts them', async () => {
  counting({ underruns: 0 })
  render(<DropoutsCard />)
  expect(await screen.findByTestId('dropouts-underruns')).toHaveTextContent('0')
  expect(screen.queryByTestId('dropouts-overloads')).not.toBeInTheDocument()
  expect(screen.queryByText(/Core Audio/)).not.toBeInTheDocument()
  expect(screen.getByText('No dropouts so far.')).toBeInTheDocument()
})

it('shows what the Windows effect counts, and claims nothing about underruns', async () => {
  counting({ lateBlocks: 0, refusedBlocks: 0 })
  render(<DropoutsCard />)
  expect(await screen.findByTestId('dropouts-lateBlocks')).toHaveTextContent('0')
  expect(screen.getByTestId('dropouts-refusedBlocks')).toHaveTextContent('0')
  expect(screen.queryByTestId('dropouts-underruns')).not.toBeInTheDocument()
  expect(screen.getByText(/does not tell the effect about underruns/)).toBeInTheDocument()
  expect(screen.getByText('Nothing counted so far.')).toBeInTheDocument()
})
