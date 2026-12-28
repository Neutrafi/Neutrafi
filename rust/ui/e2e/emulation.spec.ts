import { expect, test, type Page } from '@playwright/test'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  // Emulation controls drive the live chain, so start system audio first.
  await page.getByRole('tab', { name: 'Home' }).click()
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
  await page.getByRole('tab', { name: 'Emulation' }).click()
  await expect(page.getByRole('heading', { name: 'Emulation', exact: true })).toBeVisible()
})

const row = (page: Page, name: string) =>
  page.getByRole('group', { name: 'Devices' }).getByRole('button', { name, exact: true })

const mark = (page: Page, name: string) =>
  page.getByRole('checkbox', { name: `Include ${name} in Prev and Next` })

test('plays devices and keeps the round at four', async ({ page }) => {
  await expect(row(page, 'Your sound')).toHaveAttribute('aria-pressed', 'true')
  await row(page, 'Car').click()
  await expect(row(page, 'Car')).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByRole('heading', { name: 'Car', exact: true })).toBeVisible()
  await expect(page.getByText(/^Built-in model ·/)).toBeVisible()

  await expect(page.getByText('4 of 4 picked')).toBeVisible()
  await mark(page, 'Club PA').click()
  await expect(page.getByText('Up to 4 devices at once. Deselect one first.')).toBeVisible()
  await expect(page.getByText('4 of 4 picked')).toBeVisible()

  await page.getByRole('button', { name: 'Next' }).click()
  await expect(page.getByRole('heading', { name: 'TV bar', exact: true })).toBeVisible()
  await page.keyboard.press('ArrowLeft')
  await expect(page.getByRole('heading', { name: 'Car', exact: true })).toBeVisible()
})

test('mono, solo, the note and the report work by keyboard', async ({ page }) => {
  await page.getByRole('switch', { name: 'Mono' }).press('Space')
  await expect(page.getByTestId('emulation-status')).toContainText('in mono')

  await page.getByRole('button', { name: 'L', exact: true }).press('Enter')
  await expect(page.getByText('Solo is not a balance change.')).toBeVisible()

  await page.getByRole('textbox', { name: 'Note' }).fill('Bass is tighter')
  await page.getByRole('button', { name: 'Build report' }).press('Enter')
  await expect(page.getByText('Report ready below · nothing uploaded')).toBeVisible()
  await expect(page.getByLabel('Report preview')).toContainText('Bass is tighter')
  await page.getByRole('button', { name: 'Back to note' }).press('Enter')
  await expect(page.getByRole('textbox', { name: 'Note' })).toBeFocused()
})

test('the whole page is visible without scrolling at 1180 x 820', async ({ page }) => {
  await page.setViewportSize({ width: 1180, height: 820 })
  await row(page, 'Car').click()
  const hidden = await page
    .locator('main')
    .evaluate((main) => main.scrollHeight - main.clientHeight)
  expect(hidden).toBe(0)
})
