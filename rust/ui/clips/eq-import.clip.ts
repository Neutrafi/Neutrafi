import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

const fixture = fileURLToPath(new URL('./fixtures/autoeq-parametric.txt', import.meta.url))

test('eq-import', async ({ page }) => {
  await openApp(page, 'EQ')

  const library = page.getByTestId('eq-library')
  // With nothing saved yet, the graph offers the import.
  const importButton = page.getByRole('button', { name: 'Import…' })
  const name = page.getByTitle(/· EQ library$/)
  const sheet = page.getByTestId('eq-import-sheet')
  const confirm = sheet.getByRole('button', { name: 'Import 2 filters' })
  const more = library.getByRole('button', { name: 'More actions for autoeq-parametric' })
  await expect(importButton).toBeVisible()

  await record(page, 'eq-import', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, importButton, { scale: 1.6, say: 'Press Import…' })
    await clickLike(page, importButton)
    await expect(sheet).toBeVisible()
    await page.waitForTimeout(300)
    await zoomOut(page)
    await page.waitForTimeout(500)

    await page.getByTestId('eq-import-file').setInputFiles(fixture)
    await expect(confirm).toBeVisible()
    await page.waitForTimeout(900)
    await zoomTo(page, page.getByRole('dialog', { name: 'Import EQ' }), {
      scale: 0.95,
      say: 'Check the preview, then import',
    })
    await clickLike(page, confirm)
    await expect(sheet).toHaveCount(0)
    await zoomOut(page)

    await zoomTo(page, name, { scale: 1.6, say: 'The name of the EQ opens the library' })
    await clickLike(page, name)
    await zoomTo(page, more.locator('xpath=ancestor::li'), {
      scale: 1.6,
      say: 'The EQ is here, ready to export',
    })
    await clickLike(page, more)
    await expect(
      page.getByRole('menuitem', { name: 'Export as Equalizer APO config' }),
    ).toBeVisible()
    await page.waitForTimeout(1000)
    await page.keyboard.press('Escape')
    await zoomOut(page)
    await page.waitForTimeout(300)
  })
})
