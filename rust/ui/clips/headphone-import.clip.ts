import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, typeLike, zoomOut, zoomTo } from './record'

const fixture = fileURLToPath(new URL('./fixtures/autoeq-parametric.txt', import.meta.url))

test('headphone-import', async ({ page }) => {
  await openApp(page, 'Calibrate')
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'Headphones', exact: true }).click()

  const fileRow = page.getByTestId('import-headphone-button').locator('xpath=..')
  const modelInput = page.getByLabel('Model name')
  const use = page.getByRole('button', { name: /^Use on / })
  const chip = page.getByTestId('profile-chip')
  const menu = page.getByRole('menu', { name: 'Outputs and corrections' })

  await record(page, 'headphone-import', async () => {
    await page.waitForTimeout(400)
    // The system's file dialog cannot be recorded, so the file is set directly.
    await zoomTo(page, fileRow, { scale: 1.8, say: 'Press Choose… or drop your file' })
    await page.getByTestId('headphone-file').setInputFiles(fixture)
    await expect(page.getByTestId('import-preview')).toContainText('2 parametric bands')
    await expect(page.locator('canvas[aria-label="Imported headphone correction"]')).toBeVisible()
    await page.waitForTimeout(300)
    await zoomOut(page)

    await zoomTo(page, modelInput, { scale: 1.8, say: 'Name the model' })
    await clickLike(page, modelInput)
    await modelInput.fill('')
    await typeLike(modelInput, 'HD 600 Studio')
    await expect(modelInput).toHaveValue('HD 600 Studio')
    await page.waitForTimeout(300)
    await zoomOut(page)

    await zoomTo(page, use, { scale: 1.8, say: 'Press Use on your output' })
    await clickLike(page, use)
    await expect(page.getByText(/^On for /)).toBeVisible()
    await expect(chip).toContainText('Headphones · HD 600 Studio')
    await page.waitForTimeout(350)
    await zoomOut(page)

    await zoomTo(page, chip, { scale: 1.9, say: 'The new Profile is in the menu' })
    await clickLike(page, chip)
    await expect(menu).toBeVisible()
    await expect(menu).toContainText('Headphones · HD 600 Studio')
    await expect(menu).toContainText('Studio room')
    await page.waitForTimeout(450)
    await zoomOut(page)
    await page.waitForTimeout(250)
  })
})
