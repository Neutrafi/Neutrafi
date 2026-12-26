import AxeBuilder from '@axe-core/playwright'
import { expect, test } from '@playwright/test'

test('a fader on Home changes the EQ, and the EQ tab shows the same one', async ({ page }) => {
  await page.goto('/')
  const eq = page.getByTestId('home-eq')
  await expect(eq.getByRole('button', { name: 'EQ: Flat' })).toBeVisible()
  await eq.getByRole('slider', { name: '1k Hz gain' }).focus()
  await page.keyboard.press('PageUp')
  await expect(eq.getByTestId('home-gain-5')).toHaveText('+1.0')
  await expect(page.getByRole('heading', { name: 'Studio room + Untitled EQ' })).toBeVisible()
  await eq.getByRole('button', { name: 'Save' }).click()
  await expect(eq.getByRole('button', { name: 'Save' })).toHaveCount(0)
  await eq.getByRole('button', { name: 'Open EQ' }).click()
  await expect(page.getByTestId('eq-workspace').getByText('Untitled EQ').first()).toBeVisible()
})

test('the halves stand below each other in a narrow window, and nothing is cut off', async ({
  page,
}) => {
  // The smallest window with everything at 200 %.
  await page.setViewportSize({ width: 480, height: 700 })
  await page.goto('/')
  const [correction, eq] = await Promise.all(
    ['home-correction', 'home-eq'].map(async (id) => (await page.getByTestId(id).boundingBox())!),
  )
  expect(eq.y).toBeGreaterThanOrEqual(correction.y + correction.height)
  const beside = await page.locator('main').evaluate((main) => main.scrollWidth - main.clientWidth)
  expect(beside).toBe(0)
})

test('the first start has no serious accessibility violations', async ({ page }) => {
  await page.addInitScript(() =>
    localStorage.setItem('neutrafi.onboarding.v1', JSON.stringify({ wizardDone: true })),
  )
  await page.goto('/')
  await page.getByTestId('profile-chip').click()
  await page.getByRole('menuitemradio', { name: /^Flat/ }).click()
  await expect(page.getByTestId('home-start')).toBeVisible()
  const { violations } = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze()
  expect(violations.filter(({ impact }) => impact === 'serious' || impact === 'critical')).toEqual(
    [],
  )
})
