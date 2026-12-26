import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('backup-file', async ({ page }) => {
  await openApp(page, 'Settings')
  await page.getByRole('button', { name: 'Sync', exact: true }).click()

  const restore = page.getByTestId('sync-restore')
  const restored = page.getByTestId('sync-restored')

  await record(page, 'backup-file', async () => {
    const save = page.getByRole('button', { name: 'Back up…' })
    await zoomTo(page, save, { scale: 1.8, say: 'Press Back up… and choose a place' })
    await clickLike(page, save, { postMs: 900 })
    const open = page.getByRole('button', { name: 'Restore…' })
    await zoomTo(page, open, { scale: 1.8, say: 'On the other computer, press Restore…' })
    await clickLike(page, open)
    await expect(restore).toBeVisible()
    const start = restore.getByRole('button', { name: 'Restore', exact: true })
    await zoomTo(page, start, { scale: 1.6, say: 'Choose what comes in, then press Restore' })
    await clickLike(page, start)
    await expect(restored).toBeVisible()
    await zoomOut(page)
    await page.waitForTimeout(900)
  })
})
