import { expect, test } from '@playwright/test'
import { clickLike, glide, openApp, record, zoomOut, zoomTo } from './record'

test('home-eq', async ({ page }) => {
  await openApp(page)

  const eq = page.getByTestId('home-eq')
  const fader = eq.getByRole('slider', { name: '2k Hz gain' })
  const save = eq.getByRole('button', { name: 'Save' })
  const name = eq.getByRole('button', { name: /^EQ: / })
  await expect(name).toHaveText('Flat')

  await record(page, 'home-eq', async () => {
    await page.waitForTimeout(600)
    await zoomTo(page, fader, { scale: 1.6, say: 'Drag a fader: you hear it at once' })
    await glide(page, fader)
    const box = await fader.boundingBox()
    if (!box) throw new Error('2k Hz fader has no bounding box')
    const cx = box.x + box.width / 2
    const cy = box.y + box.height / 2
    await page.mouse.down()
    await page.waitForTimeout(100)
    await page.mouse.move(cx, cy - 45, { steps: 12 })
    await page.waitForTimeout(200)
    await page.mouse.up()
    await expect(name).toHaveText('Untitled EQ')
    await page.waitForTimeout(900)

    await zoomTo(page, save, { scale: 1.6, say: 'Press Save to keep it in the Library' })
    await clickLike(page, save)
    await expect(save).toHaveCount(0)
    await page.waitForTimeout(500)

    await zoomTo(page, name, { scale: 1.6, say: 'Open the menu on its name to load another EQ' })
    await clickLike(page, name)
    await expect(eq.getByRole('menuitemradio', { name: 'Untitled EQ' })).toBeChecked()
    await page.waitForTimeout(1100)
    await page.keyboard.press('Escape')
    await zoomOut(page)
    await page.waitForTimeout(600)
  })
})
