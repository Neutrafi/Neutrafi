import { expect, test } from '@playwright/test'
import { clickLike, haveRoom, installCursor, record, zoomOut, zoomTo } from './record'

test('outputs-full-range', async ({ page }) => {
  await installCursor(page)
  await haveRoom(page)
  // The preview's USB output has a second volume only in this scenario.
  await page.goto('/?outputs=quiet')
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
  await page.getByRole('tab', { name: 'Outputs' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Outputs' })).toBeVisible()

  const row = page.getByTestId('device-row-out-main')
  const details = row.getByText('Details', { exact: true })
  const button = row.getByRole('button', { name: /^Use the full range/ })

  await record(page, 'outputs-full-range', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, details, { scale: 1.9, say: 'Open Details on the USB device' })
    await clickLike(page, details)
    await page.waitForTimeout(300)

    await zoomTo(page, button, { scale: 1.7, say: 'Press Use the full range' })
    await page.waitForTimeout(900)
    await clickLike(page, button)
    await expect(row.getByRole('status')).toContainText('as loud as before')
    await zoomTo(page, row.getByRole('status'), {
      scale: 1.7,
      say: 'As loud as before, with room above',
    })
    await page.waitForTimeout(1200)
    await zoomOut(page)
    await page.waitForTimeout(300)
  })
})
