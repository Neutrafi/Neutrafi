import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('sync-let-in', async ({ page }) => {
  await openApp(page)
  await page.evaluate(async (mock) => {
    const { setMockSync } = (await import(mock)) as typeof import('../src/lib/mock')
    setMockSync('join-request')
  }, '/src/lib/mock/index.ts')

  const allow = page.getByTestId('sync-allow')
  const look = page.getByRole('button', { name: 'Look…' })
  await expect(look).toBeVisible()

  await record(page, 'sync-let-in', async () => {
    await zoomTo(page, look, { scale: 1.8, say: 'Another computer asks. Press Look…' })
    await clickLike(page, look)
    await zoomTo(page, allow.getByTestId('sync-number'), {
      scale: 1.8,
      say: 'Compare it with the number on the new computer',
    })
    await page.waitForTimeout(1100)
    const same = allow.getByRole('button', { name: 'Same number, let it in' })
    await zoomTo(page, same, { scale: 1.8, say: 'Press Same number, let it in' })
    await clickLike(page, same)
    await expect(allow).toHaveCount(0)
    await zoomOut(page)
    await page.waitForTimeout(600)
  })
})
