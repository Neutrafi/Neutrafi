import AxeBuilder from '@axe-core/playwright'
import { expect, test, type Page } from '@playwright/test'

async function openMixer(page: Page) {
  await page.goto('/?outputs=mixer')
  await page.getByRole('tab', { name: 'Outputs' }).click()
  await page.getByRole('button', { name: 'Mixer' }).click()
  await expect(page.getByRole('group', { name: 'Mic 1' })).toBeVisible()
}

async function setLevel(page: Page, source: string, db: string) {
  const field = page.getByRole('textbox', { name: `${source} in Speakers mix level in dB` })
  await field.fill(db)
  await field.press('Enter')
  await expect(field).toHaveValue(db)
}

async function expectNoViolations(page: Page) {
  const results = await new AxeBuilder({ page }).include('#main-content').analyze()
  expect(
    results.violations.filter(({ impact }) => impact === 'serious' || impact === 'critical'),
  ).toEqual([])
}

test('sets a mix, keeps unknown apart and restores it on request', async ({ page }) => {
  await openMixer(page)
  await expectNoViolations(page)

  const mic = page.getByRole('slider', { name: 'Mic 1 in Speakers mix level' })
  await expect(mic).toHaveAttribute('aria-valuetext', 'Unknown')
  await mic.focus()
  await page.keyboard.press('ArrowUp')
  await expect(mic).toHaveAttribute('aria-valuetext', 'Unknown')

  await setLevel(page, 'Mic 1', '-12')
  await setLevel(page, 'Computer 1-2', '0')
  await mic.focus()
  await page.keyboard.press('ArrowUp')
  await expect(mic).toHaveAttribute('aria-valuetext', '-11 dB')

  await page.getByRole('button', { name: 'Mute Mic 1 in Speakers mix' }).click()
  await expect(page.getByRole('button', { name: 'Mute Mic 1 in Speakers mix' })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
  await page.getByRole('button', { name: 'Restore last mix' }).click()
  await expect(page.getByText('Neutrafi sent the last mix to the interface.')).toBeVisible()
  await expectNoViolations(page)
})

for (const scheme of ['dark', 'light'] as const) {
  test(`fits the smallest window, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme })
    await page.setViewportSize({ width: 960, height: 560 })
    await openMixer(page)
    await setLevel(page, 'Mic 1', '-12')
    await setLevel(page, 'Computer 1-2', '0')
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    )
    expect(overflow).toBeLessThanOrEqual(0)
    await expectNoViolations(page)
    await page.screenshot({ path: `test-results/mixer-960-${scheme}.png`, fullPage: true })
    await page.setViewportSize({ width: 1180, height: 1100 })
    await page.screenshot({ path: `test-results/mixer-1180-${scheme}.png`, fullPage: true })
  })
}
