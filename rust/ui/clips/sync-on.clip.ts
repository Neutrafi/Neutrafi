import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, typeLike, zoomOut, zoomTo } from './record'

test('sync-on', async ({ page }) => {
  await openApp(page, 'Settings')
  await page.getByRole('button', { name: 'Sync', exact: true }).click()

  const server = page.getByTestId('sync-server')
  const address = server.getByLabel('Address')
  const key = page.getByTestId('sync-recovery-key')

  await record(page, 'sync-on', async () => {
    const own = page.getByRole('button', { name: 'Use your own server…' })
    await zoomTo(page, own, { scale: 1.8, say: 'Press Use your own server…' })
    await clickLike(page, own)
    await expect(server).toBeVisible()

    await zoomTo(page, address, { scale: 1.8, say: 'Type the address of the server' })
    await clickLike(page, address, { postMs: 200 })
    await typeLike(address, 'sync.mira.home')
    const check = server.getByRole('button', { name: 'Check' })
    await zoomTo(page, check, { scale: 1.8, say: 'Press Check' })
    await clickLike(page, check)
    const signIn = server.getByRole('button', { name: 'Sign in', exact: true })
    await zoomTo(page, signIn, { scale: 1.8, say: 'Press Sign in' })
    await clickLike(page, signIn)
    await zoomOut(page)

    // In the preview the browser is done after a moment.
    await expect(key).toBeVisible()
    const show = key.getByRole('button', { name: 'Show the key' })
    await zoomTo(page, show, { scale: 1.8, say: 'Press Show the key' })
    await clickLike(page, show)
    const save = key.getByRole('button', { name: 'Save to a file…' })
    await zoomTo(page, save, { scale: 1.8, say: 'Keep the key in a safe place' })
    await clickLike(page, save)
    const done = key.getByRole('button', { name: 'Done' })
    await zoomTo(page, done, { scale: 1.8 })
    await clickLike(page, done)
    await zoomTo(page, page.getByTestId('sync-status'), { scale: 1.6, say: 'Sync is on' })
    await page.waitForTimeout(700)
    await zoomOut(page)
  })
})
