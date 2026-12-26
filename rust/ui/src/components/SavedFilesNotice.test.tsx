import { act, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { expect, it, vi } from 'vitest'
import { SavedFilesNotice } from '@/components/SavedFilesNotice'
import { savedFilesProblems } from '@/lib/configApi'

const captured = vi.hoisted(() => ({ notice: () => {} }))

vi.mock('@/lib/configApi', () => ({ savedFilesProblems: vi.fn() }))
vi.mock('@/lib/outputsApi', () => ({
  subscribeOutputNotices: vi.fn(async (onNotice: () => void) => {
    captured.notice = onNotice
    return () => {}
  }),
}))

const DAMAGED = 'The file with your sound settings was damaged.'
const FULL = 'Neutrafi could not save your sound settings.'

async function problemsAre(...problems: string[]) {
  vi.mocked(savedFilesProblems).mockResolvedValue(problems)
  await act(async () => captured.notice())
}

it('shows each problem until it is closed or over, and again when it comes back', async () => {
  const user = userEvent.setup()
  vi.mocked(savedFilesProblems).mockResolvedValue([DAMAGED])
  render(<SavedFilesNotice />)
  expect(await screen.findByRole('alert')).toHaveTextContent(DAMAGED)
  await user.click(screen.getByRole('button', { name: 'Dismiss' }))
  expect(screen.queryByRole('alert')).not.toBeInTheDocument()

  await problemsAre(DAMAGED, FULL)
  expect(await screen.findByRole('alert')).toHaveTextContent(FULL)
  expect(screen.queryByText(DAMAGED)).not.toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: 'Dismiss' }))

  await problemsAre(DAMAGED)
  await problemsAre(DAMAGED, FULL)
  await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent(FULL))

  await problemsAre(DAMAGED)
  await waitFor(() => expect(screen.queryByRole('alert')).not.toBeInTheDocument())
})
