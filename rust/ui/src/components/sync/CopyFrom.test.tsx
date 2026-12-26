import { screen, within } from '@testing-library/react'
import { afterEach, beforeEach, expect, it } from 'vitest'
import { openApp, resetSync } from '@/test/sync'

beforeEach(resetSync)
afterEach(resetSync)

const MENU = { name: /^Copy from .* for Main Output$/ }

it('takes the sound of an output on another computer', async () => {
  const { user, commands } = openApp('on')
  await user.click(await screen.findByRole('tab', { name: 'Outputs' }))
  await user.click(
    await screen.findByRole('button', {
      name: 'Copy from another output or computer: sound for Main Output',
    }),
  )
  await user.click(screen.getByRole('menuitem', { name: 'Main Output on Studio PC' }))
  expect(commands.calls('sync_take_output_sounds')).toEqual([
    { take: [{ outputId: 'out-main', offerId: 'offer-1' }] },
  ])
  expect(
    await screen.findByText('Main Output now has the sound of Main Output on Studio PC.'),
  ).toBeInTheDocument()
})

it('has only the outputs of this computer without sync', async () => {
  const { user } = openApp('off')
  await user.click(await screen.findByRole('tab', { name: 'Outputs' }))
  await user.click(await screen.findByRole('button', MENU))
  expect(within(screen.getByRole('menu')).queryByText(/Studio PC/)).not.toBeInTheDocument()
})
