import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('outputs-device-report', async ({ page }) => {
  await openApp(page, 'Outputs')
  await expect(page.getByRole('heading', { level: 1, name: 'Outputs' })).toBeVisible()

  const row = page
    .locator('[data-testid^="device-row-"]')
    .filter({ has: page.getByText('USB · output') })
    .first()
  const details = row.getByText('Details', { exact: true })
  const save = row.getByRole('button', { name: /^Save device report/ })
  const github = row.getByRole('button', { name: 'Report device on GitHub' })

  await record(page, 'outputs-device-report', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, details, { scale: 1.9, say: 'Open Details on a USB device' })
    await clickLike(page, details)
    await page.waitForTimeout(300)

    await zoomTo(page, save, { scale: 1.9, say: 'Press Save device report…' })
    await clickLike(page, save)
    await expect(row.getByRole('status')).toContainText('Neutrafi-device-report-')
    await page.waitForTimeout(700)

    await zoomTo(page, github, { scale: 1.9, say: 'Attach the file to the issue' })
    await page.waitForTimeout(900)
    await zoomOut(page)
    await page.waitForTimeout(300)
  })
})
