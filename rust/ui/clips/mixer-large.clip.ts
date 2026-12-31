import { expect, test } from '@playwright/test'
import { clickLike, haveRoom, installCursor, record, zoomOut, zoomTo } from './record'

test('mixer-large', async ({ page }) => {
  await installCursor(page)
  await haveRoom(page)
  // The preview's two large interfaces.
  await page.goto('/?outputs=mixer-large')
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
  await page.getByRole('tab', { name: 'Outputs' }).click()
  await page.getByRole('button', { name: 'Mixer' }).click()

  const unit = page.getByRole('combobox', { name: 'Interface' })
  const mix = page.getByRole('combobox', { name: 'Mix', exact: true })
  const inputs = page.locator('summary', { hasText: 'Inputs' })
  const phantom = page.getByRole('button', { name: 'Input 1-4 48V' })
  await expect(mix).toBeVisible()

  await record(page, 'mixer-large', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, mix, { scale: 1.7, say: 'Choose a mix from the list' })
    await mix.selectOption({ label: 'Mix C' })
    await page.waitForTimeout(700)
    await zoomTo(page, inputs, { scale: 1.6, say: 'Open a group of controls' })
    await clickLike(page, inputs)
    await zoomTo(page, phantom, { scale: 1.8, say: 'Press 48V: it asks first' })
    await clickLike(page, phantom)
    await page.waitForTimeout(1200)
    await zoomTo(page, phantom, { scale: 1.8, say: 'Press again to turn it on' })
    await clickLike(page, phantom)
    await expect(phantom).toHaveAttribute('aria-pressed', 'true')
    await zoomOut(page)
    await zoomTo(page, unit, { scale: 1.7, say: 'Choose another interface' })
    await unit.selectOption({ index: 1 })
    await page.waitForTimeout(900)
    await zoomOut(page)
    await page.waitForTimeout(500)
  })
})
