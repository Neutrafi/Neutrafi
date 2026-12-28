import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('emulation-devices', async ({ page }) => {
  await openApp(page)

  const tab = page.getByRole('tab', { name: 'Emulation' })
  const devices = page.getByRole('group', { name: 'Devices' })
  const car = devices.getByRole('button', { name: 'Car', exact: true })
  const mark = page.getByRole('checkbox', { name: 'Include Club PA in Prev and Next' })
  const tvMark = page.getByRole('checkbox', { name: 'Include TV bar in Prev and Next' })
  const next = page.getByRole('button', { name: 'Next' })

  await record(page, 'emulation-devices', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, tab, { scale: 1.9, say: 'Open Emulation' })
    await clickLike(page, tab)
    await expect(page.getByRole('heading', { name: 'Emulation', exact: true })).toBeVisible()
    await zoomOut(page)

    await zoomTo(page, car, { scale: 1.6, say: 'Press a device to hear it' })
    await clickLike(page, car)
    await expect(page.getByRole('heading', { name: 'Car', exact: true })).toBeVisible()
    await page.waitForTimeout(500)

    await zoomTo(page, tvMark, { scale: 1.8, say: 'The marks choose up to 4 for Next' })
    await clickLike(page, tvMark)
    await zoomTo(page, mark, { scale: 1.8 })
    await clickLike(page, mark)
    await expect(mark).toBeChecked()

    await zoomTo(page, next, { scale: 1.6, say: 'Press Next to hear the next one' })
    await clickLike(page, next)
    await expect(page.getByRole('heading', { name: 'Club PA', exact: true })).toBeVisible()
    await page.waitForTimeout(700)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
