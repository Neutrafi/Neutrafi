import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('sync-new-computer', async ({ page }) => {
  await openApp(page, 'Settings')
  await page.getByRole('button', { name: 'Sync', exact: true }).click()
  // The sign-in is the same as on the first computer, so the clip starts after it.
  const goTo = (name: 'locked' | 'compare') =>
    page.evaluate(
      async ([mock, name]) => {
        const { setMockSync } = (await import(mock)) as typeof import('../src/lib/mock')
        setMockSync(name)
      },
      ['/src/lib/mock/index.ts', name] as const,
    )
  await goTo('locked')
  await expect(page.getByTestId('sync-let-in')).toBeVisible()

  const number = page.getByTestId('sync-same-number')
  const bring = page.getByTestId('sync-bring')
  const outputs = page.getByTestId('sync-outputs')

  await record(page, 'sync-new-computer', async () => {
    await page.waitForTimeout(1000)
    await goTo('compare')
    await zoomTo(page, number.getByTestId('sync-number'), {
      scale: 1.8,
      say: 'Compare it with the number on the other computer',
    })
    await page.waitForTimeout(1100)
    const same = number.getByRole('button', { name: 'It is the same' })
    await zoomTo(page, same, { scale: 1.8, say: 'The same number? Press It is the same' })
    await clickLike(page, same)
    await zoomOut(page)

    await expect(bring).toBeVisible()
    const start = bring.getByRole('button', { name: 'Start sync' })
    await zoomTo(page, start, { scale: 1.6, say: 'Both sounds are kept. Press Start sync' })
    await clickLike(page, start)
    await zoomOut(page)

    await expect(outputs).toBeVisible()
    await zoomTo(page, outputs.getByLabel('Sound for Main Output'), {
      scale: 1.8,
      say: 'Choose a sound for each output',
    })
    await page.waitForTimeout(700)
    const use = outputs.getByRole('button', { name: 'Use these' })
    await zoomTo(page, use, { scale: 1.8, say: 'Press Use these' })
    await clickLike(page, use)
    await expect(outputs).toHaveCount(0)
    await zoomOut(page)
    await page.waitForTimeout(600)
  })
})
