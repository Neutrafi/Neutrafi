import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('emulation-compare', async ({ page }) => {
  await openApp(page, 'Emulation')

  const mono = page.getByRole('switch', { name: 'Mono' })
  const left = page.getByRole('button', { name: 'L', exact: true })
  const both = page.getByRole('button', { name: 'Both', exact: true })
  const before = page.getByRole('button', { name: 'Before' })
  const after = page.getByRole('button', { name: 'After' })
  await expect(before).toBeEnabled()

  await record(page, 'emulation-compare', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, mono, { scale: 1.6, say: 'Switch on Mono' })
    await clickLike(page, mono)
    await expect(mono).toBeChecked()
    await zoomTo(page, page.getByRole('group', { name: 'Solo channel' }), {
      scale: 1.6,
      say: 'Play one channel alone',
    })
    await clickLike(page, left)
    await expect(page.getByText('Solo is not a balance change.')).toBeVisible()
    await page.waitForTimeout(500)
    await clickLike(page, both)

    await zoomTo(page, before, { scale: 1.6, say: 'Press Before: no correction' })
    await clickLike(page, before)
    await expect(before).toHaveAttribute('aria-pressed', 'true')
    await page.waitForTimeout(900)
    await zoomTo(page, after, { scale: 1.6, say: 'Press After to bring it back' })
    await clickLike(page, after)
    await expect(after).toHaveAttribute('aria-pressed', 'true')
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
