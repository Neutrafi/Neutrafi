import { act, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import * as persistence from '@/lib/capturePersistence'
import { resetMockBackend } from '@/lib/mock'
import { navigateTo } from '@/onboarding/navigation'
import { DRAFT_STORAGE_KEY, createDraft, loadSavedDraft } from '@/lib/survey'
import { CalibratePage } from './CalibratePage'

vi.mock('@/pages/calibrate/RoomSurvey', () => ({
  RoomSurvey: ({ mode }: { mode: string }) => <p>Survey: {mode}</p>,
}))

const release = vi.spyOn(persistence, 'deleteSurvey')

/** Open the page at `path` while a draft with two measured spots is kept. */
function openWithDraft(path: string) {
  const draft = createDraft({ step: 'measure' })
  draft.points = draft.points.map((point, index) => ({ ...point, captured: index < 2 }))
  window.localStorage.setItem(DRAFT_STORAGE_KEY, JSON.stringify(draft))
  window.history.replaceState(null, '', path)
  render(<CalibratePage onSaveProfile={vi.fn()} onActivate={vi.fn()} activeProfileId={null} />)
  return draft
}

const question = () => screen.queryByRole('dialog', { name: 'Discard this draft?' })
/** What the tray and Home do for a new measurement. */
const openFromTray = () =>
  act(() => navigateTo('calibrate', undefined, '/calibrate/survey?mode=new'))

beforeEach(() => {
  resetMockBackend()
  window.localStorage.clear()
  window.sessionStorage.clear()
  release.mockClear()
})

describe('the pages of Calibrate', () => {
  it('give the focus to their heading, and so does the hub on the way back', async () => {
    const user = userEvent.setup()
    openWithDraft('/calibrate')
    await user.click(screen.getByRole('button', { name: 'Add file' }))
    expect(screen.getByRole('heading', { level: 1, name: 'Microphones' })).toHaveFocus()
    await user.click(screen.getByRole('button', { name: 'Calibrate' }))
    expect(screen.getByRole('heading', { level: 1, name: 'Calibrate' })).toHaveFocus()
  })
})

describe('a new measurement while a draft is kept', () => {
  it.each([
    ['the hub', '/calibrate', () => screen.getByRole('button', { name: 'Calibrate speakers' })],
    ['its own address', '/calibrate/survey?mode=new', null],
  ])('asks before it deletes the spots, from %s', async (_, path, button) => {
    const user = userEvent.setup()
    const draft = openWithDraft(path)
    if (button) await user.click(button())
    expect(question()).toHaveTextContent('2 spots will be lost.')

    await user.click(screen.getByRole('button', { name: 'Keep draft' }))
    expect(question()).toBeNull()
    expect(release).not.toHaveBeenCalled()
    expect(loadSavedDraft()?.id).toBe(draft.id)

    await user.click(screen.getByRole('button', { name: 'Calibrate speakers' }))
    await user.click(screen.getByRole('button', { name: 'Discard draft' }))
    expect(await screen.findByText('Survey: new')).toBeInTheDocument()
    expect(release).toHaveBeenCalledWith(draft.id)
    expect(loadSavedDraft()).toBeNull()
  })

  it('stays in the open survey when the tray asks for one', () => {
    openWithDraft('/calibrate/survey?mode=resume')
    openFromTray()
    expect(window.location.search).toBe('?mode=new')
    expect(screen.getByText('Survey: resume')).toBeInTheDocument()
    expect(question()).toBeNull()
  })
})

describe('the addresses of the two sides', () => {
  const pressed = (name: string) =>
    expect(screen.getByRole('button', { name })).toHaveAttribute('aria-pressed', 'true')

  it('always shows Headphones at its address, and the switch changes the address', async () => {
    const user = userEvent.setup()
    window.history.replaceState(null, '', '/calibrate/headphones')
    render(<CalibratePage onSaveProfile={vi.fn()} onActivate={vi.fn()} activeProfileId={null} />)
    pressed('Headphones')
    await user.click(screen.getByRole('button', { name: 'Speakers' }))
    expect(window.location.pathname).toBe('/calibrate')
    pressed('Speakers')
    await user.click(screen.getByRole('button', { name: 'Headphones' }))
    expect(window.location.pathname).toBe('/calibrate/headphones')
    expect(screen.getByRole('button', { name: 'Headphones' })).toHaveFocus()
  })
})
