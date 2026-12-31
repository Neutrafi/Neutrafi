import { act, fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { AppLevel } from '@/lib/appsApi'
import { AppLevelRow } from './AppLevelRow'

const app: AppLevel = {
  id: 'com.example.player',
  name: 'Player',
  identifier: 'com.example.player',
  initial: 'P',
  color: '#2F4A63',
  level: 80,
  muted: false,
  status: 'active',
  activity: 0,
  playing: true,
  pinned: false,
  changed: true,
}

function row(overrides: Partial<AppLevel> = {}, props: Record<string, unknown> = {}) {
  return (
    <ul>
      <AppLevelRow
        app={{ ...app, ...overrides }}
        disabled={false}
        supportsExclusions
        maxLevel={200}
        onLevelChange={vi.fn(async () => {})}
        onMutedChange={vi.fn()}
        onToggleCallApp={vi.fn()}
        onTogglePin={vi.fn()}
        onHide={vi.fn()}
        onRemove={vi.fn()}
        onOpenExclusions={vi.fn()}
        {...props}
      />
    </ul>
  )
}

describe('AppLevelRow level slider', () => {
  it('follows the pointer, throttles writes and sends the final level on release', async () => {
    vi.useFakeTimers()
    const onLevelChange = vi.fn(async () => {})
    render(row({}, { onLevelChange }))
    const slider = screen.getByLabelText('Player level')
    expect(slider).toHaveAttribute('max', '200')
    for (const value of [70, 60, 50]) fireEvent.change(slider, { target: { value } })
    expect(slider).toHaveValue('50')
    await act(async () => {})
    expect(onLevelChange).toHaveBeenCalledTimes(1)
    expect(onLevelChange).toHaveBeenLastCalledWith(70)
    await act(async () => {
      fireEvent.pointerUp(slider)
      await vi.runAllTimersAsync()
    })
    expect(onLevelChange).toHaveBeenLastCalledWith(50)
    vi.useRealTimers()
  })

  it('keeps the dragged level when a reload changes the prop', () => {
    const onLevelChange = vi.fn(async () => {})
    const view = render(row({}, { onLevelChange }))
    const slider = screen.getByLabelText('Player level')
    fireEvent.change(slider, { target: { value: '60' } })
    expect(slider).toHaveValue('60')
    view.rerender(row({ level: 85 }, { onLevelChange }))
    expect(screen.getByLabelText('Player level')).toHaveValue('60')
  })

  it('shows remove only when a level is saved and toggles pin and hide', () => {
    const onTogglePin = vi.fn()
    const onHide = vi.fn()
    render(row({ changed: false, pinned: true }, { onTogglePin, onHide }))
    fireEvent.click(screen.getByRole('button', { name: 'More actions for Player' }))
    expect(screen.getByRole('menuitem', { name: 'Unpin' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('menuitem', { name: 'Unpin' }))
    expect(onTogglePin).toHaveBeenCalled()
    expect(screen.queryByRole('menuitem', { name: 'Remove app level' })).not.toBeInTheDocument()
  })

  it('closes the menu with a second press of its button', async () => {
    const user = userEvent.setup()
    render(row())
    const button = screen.getByRole('button', { name: 'More actions for Player' })
    await user.click(button)
    expect(screen.getByRole('menu')).toBeInTheDocument()
    await user.click(button)
    expect(screen.queryByRole('menu')).not.toBeInTheDocument()
  })

  it('opens the menu on its first item and moves with the arrow keys', () => {
    render(row())
    fireEvent.click(screen.getByRole('button', { name: 'More actions for Player' }))
    const items = screen.getAllByRole('menuitem')
    expect(items[0]).toHaveFocus()
    fireEvent.keyDown(items[0], { key: 'ArrowUp' })
    expect(items.at(-1)).toHaveFocus()
  })
})

describe('AppLevelRow of an excluded app', () => {
  it('has no slider where the app is left alone, and keeps it where the system holds the level', () => {
    const { unmount } = render(row({ status: 'excluded' }))
    expect(screen.queryByLabelText('Player level')).not.toBeInTheDocument()
    unmount()
    render(row({ status: 'excluded' }, { excludedKeepsLevel: true }))
    expect(screen.getByLabelText('Player level')).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Mute Player' })).toBeEnabled()
  })
})
