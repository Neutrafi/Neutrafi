import { expect, test } from '@playwright/test'
import { startSurvey } from './survey-helpers'

// A 1280 × 800 window with everything at 200 %.
test.use({ viewport: { width: 640, height: 400 } })

test('Settings is not wider than the window', async ({ page }) => {
  await page.goto('/settings')
  await expect(page.getByTestId('settings-appearance')).toBeVisible()
  const beside = await page.locator('main').evaluate((main) => main.scrollWidth - main.clientWidth)
  expect(beside).toBe(0)
})

test('the gear brings the Settings tab into view', async ({ page }) => {
  await page.goto('/')
  const tab = page.getByRole('tab', { name: 'Settings', exact: true })
  await expect(tab).not.toBeInViewport()
  await page.getByTestId('settings-gear').click()
  // The tab list scrolls by whole pixels, so 1 px of the 73 px tab may stay out of view.
  await expect(tab).toBeInViewport({ ratio: 72 / 73 })
})

test('the names of the survey phases do not cover each other', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await startSurvey(page)
  const phases = page.getByTestId('survey-phases').locator('li')
  await expect(phases).toHaveCount(4)
  const boxes = await phases.evaluateAll((all) =>
    all.map((phase) => {
      const box = phase.getBoundingClientRect()
      return { left: box.left, right: box.right, top: box.top, bottom: box.bottom }
    }),
  )
  for (let i = 0; i < boxes.length; i += 1) {
    for (let j = i + 1; j < boxes.length; j += 1) {
      const a = boxes[i]
      const b = boxes[j]
      const apart = a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top
      expect(apart).toBe(true)
    }
  }
})

for (const view of ['EQ', 'Target']) {
  test(`${view} is not wider than the window`, async ({ page }) => {
    await page.goto('/')
    await page.getByRole('tab', { name: 'EQ', exact: true }).click()
    await page.getByRole('button', { name: view, exact: true }).last().click()
    if (view === 'EQ') await page.getByRole('button', { name: 'Add band' }).click()
    else await expect(page.getByTestId('room-target-bar')).toBeAttached()
    const beside = await page
      .locator('main')
      .evaluate((main) => main.scrollWidth - main.clientWidth)
    expect(beside).toBe(0)
  })
}

test('the two sides of Calibrate are not wider than the window', async ({ page }) => {
  for (const path of ['/calibrate', '/calibrate/headphones']) {
    await page.goto(path)
    await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
    const beside = await page
      .locator('main')
      .evaluate((main) => main.scrollWidth - main.clientWidth)
    expect(beside).toBe(0)
  }
})
