import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { expect, it, vi } from 'vitest'
import { MenuButton } from './MenuButton'

it('moves through the items with the arrow keys, Home and End', async () => {
  const user = userEvent.setup()
  const onSelect = vi.fn()
  render(
    <MenuButton
      label="Export EQ"
      items={[
        { label: 'APO', onSelect: vi.fn() },
        { label: 'Off', onSelect: vi.fn(), disabled: true },
        { label: 'CSV', onSelect },
        { label: 'REW', onSelect: vi.fn() },
      ]}
    >
      Export
    </MenuButton>,
  )
  await user.click(screen.getByRole('button', { name: 'Export EQ' }))
  const item = (name: string) => screen.getByRole('menuitem', { name })
  expect(item('APO')).toHaveFocus()
  await user.keyboard('{ArrowDown}')
  expect(item('CSV')).toHaveFocus()
  await user.keyboard('{End}{ArrowDown}')
  expect(item('APO')).toHaveFocus()
  await user.keyboard('{ArrowUp}')
  expect(item('REW')).toHaveFocus()
  await user.keyboard('{Home}{ArrowDown}{Enter}')
  expect(onSelect).toHaveBeenCalledTimes(1)
})

it('closes when Tab moves the focus out of the menu', async () => {
  const user = userEvent.setup()
  render(
    <>
      <MenuButton label="Export EQ" items={[{ label: 'APO', onSelect: vi.fn() }]}>
        Export
      </MenuButton>
      <button type="button">Next</button>
    </>,
  )
  await user.click(screen.getByRole('button', { name: 'Export EQ' }))
  await user.tab()
  expect(screen.getByRole('button', { name: 'Next' })).toHaveFocus()
  expect(screen.queryByRole('menu')).not.toBeInTheDocument()
})

it('marks the chosen one of several, also when two have the same name', async () => {
  const user = userEvent.setup()
  const onSelect = vi.fn()
  render(
    <MenuButton
      label="EQ"
      items={[
        { id: 'a', label: 'Vocal', checked: false, onSelect },
        { id: 'b', label: 'Vocal', checked: true, onSelect: vi.fn() },
        { label: 'New EQ', onSelect: vi.fn() },
      ]}
    >
      Vocal
    </MenuButton>,
  )
  await user.click(screen.getByRole('button', { name: 'EQ' }))
  const [first, second] = screen.getAllByRole('menuitemradio', { name: 'Vocal' })
  expect(first).not.toBeChecked()
  expect(second).toBeChecked()
  expect(screen.getByRole('menuitem', { name: 'New EQ' })).toBeInTheDocument()
  await user.click(first)
  expect(onSelect).toHaveBeenCalledTimes(1)
})
