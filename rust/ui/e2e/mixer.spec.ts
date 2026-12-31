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

async function openLargeMixer(page: Page) {
  await page.goto('/?outputs=mixer-large')
  await page.getByRole('tab', { name: 'Outputs' }).click()
  await page.getByRole('button', { name: 'Mixer' }).click()
  await expect(page.getByRole('group', { name: 'Mixer 1', exact: true })).toBeVisible()
}

async function expectUsable(page: Page, picture: string) {
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  )
  expect(overflow).toBeLessThanOrEqual(0)
  await expectNoViolations(page)
  await page.screenshot({ path: `test-results/${picture}.png`, fullPage: true })
}

for (const scheme of ['dark', 'light'] as const) {
  test(`keeps a large interface usable, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme })
    await page.setViewportSize({ width: 1280, height: 800 })
    await openLargeMixer(page)
    // The chosen source can be read whole: "Analogue 1", not "Analogue".
    const overflow = await page
      .getByRole('group', { name: 'Mixer 1', exact: true })
      .getByRole('combobox')
      .evaluate((select: HTMLSelectElement) => {
        const style = getComputedStyle(select)
        const draw = document.createElement('canvas').getContext('2d')!
        draw.font = `${style.fontSize} ${style.fontFamily}`
        const room =
          select.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight)
        return draw.measureText(select.selectedOptions[0].text).width - room
      })
    expect(overflow).toBeLessThanOrEqual(0)
    await page.locator('summary', { hasText: 'Inputs' }).click()
    const phantom = page.getByRole('button', { name: 'Input 1-4 48V' })
    // A double click must not switch 48 V on.
    await phantom.dblclick()
    await expect(phantom).toHaveAttribute('aria-pressed', 'false')
    await expect(page.getByText(/48 V can damage some microphones/)).toBeVisible()
    await expectUsable(page, `mixer-18i20-1280-${scheme}`)
    await phantom.click()
    await expect(phantom).toHaveAttribute('aria-pressed', 'true')

    await page.getByRole('combobox', { name: 'Interface' }).selectOption({ index: 1 })
    await expect(page.getByRole('group', { name: 'Mic/Line 1', exact: true })).toBeVisible()
    await page
      .getByRole('combobox', { name: 'Mix', exact: true })
      .selectOption({ label: 'Phones 7/8' })
    await expectUsable(page, `mixer-ucx2-1280-${scheme}`)

    await page.setViewportSize({ width: 960, height: 560 })
    await expectUsable(page, `mixer-large-960-${scheme}`)
  })
}
