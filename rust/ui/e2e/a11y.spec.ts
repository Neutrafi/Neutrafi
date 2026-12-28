import AxeBuilder from '@axe-core/playwright'
import { expect, test } from '@playwright/test'
import { startSurvey } from './survey-helpers'

test.describe.configure({ timeout: 60_000 })

test('has no serious or critical automated accessibility violations on Home and Settings', async ({
  page,
}) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()

  const home = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze()
  const homeSerious = home.violations.filter(
    (violation) => violation.impact === 'serious' || violation.impact === 'critical',
  )
  expect(
    homeSerious.map((violation) => ({
      id: violation.id,
      impact: violation.impact,
      nodes: violation.nodes.map((node) => node.target.join(' ')).slice(0, 4),
    })),
  ).toEqual([])

  await page.getByRole('tab', { name: 'Settings' }).click()
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible()

  await expectNoSeriousViolations(page)

  await page.getByRole('button', { name: 'Remote devices' }).click()
  await expect(page.getByTestId('settings-remote')).toBeVisible()
  await expectNoSeriousViolations(page)

  await page.getByRole('button', { name: 'Appearance' }).click()
  await expect(page.getByRole('button', { name: 'Dark', exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'Dark', exact: true }).click()
  await expect(page.locator('html')).toHaveAttribute('data-mode', 'dark')
  await page.getByRole('tab', { name: 'Home' }).click()
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.getByRole('tab', { name: 'Settings' }).click()
  await expectNoSeriousViolations(page)

  await page.goto('/popover')
  await expect(page.getByTestId('dense-popover')).toBeVisible()
  await expectNoSeriousViolations(page)
})

async function expectNoSeriousViolations(page: import('@playwright/test').Page) {
  const results = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze()
  const serious = results.violations.filter(
    (violation) => violation.impact === 'serious' || violation.impact === 'critical',
  )
  expect(
    serious.map((violation) => ({
      id: violation.id,
      impact: violation.impact,
      nodes: violation.nodes.map((node) => node.target.join(' ')).slice(0, 4),
    })),
  ).toEqual([])
}

test('new Settings sections, wizard and manage-profiles sheet pass axe', async ({ page }) => {
  await page.goto('/settings?mockPlugin=clap')
  for (const name of ['General', 'Shortcuts', 'HUD', 'Plugin', 'Permissions', 'Privacy', 'About']) {
    await page.getByRole('button', { name, exact: true }).click()
    await expect(page.getByTestId(`settings-${name.toLowerCase()}`)).toBeVisible()
    await expectNoSeriousViolations(page)
  }

  await page.goto('/?onboarding=1')
  await expect(page.getByTestId('onboarding-wizard')).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.getByTestId('wizard-skip').click()

  await page.getByTestId('profile-chip').click()
  await page.getByRole('menuitem', { name: /Manage profiles/ }).click()
  await expect(page.getByTestId('manage-profiles')).toBeVisible()
  await expectNoSeriousViolations(page)
})

test('calibrate and emulation surfaces have no serious or critical violations', async ({
  page,
}) => {
  await page.addInitScript(() =>
    window.localStorage.setItem(
      'neutrafi.mock.config.v1',
      JSON.stringify({ eq: { online_search: false } }),
    ),
  )
  await page.goto('/')
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expectNoSeriousViolations(page)

  // The Headphones side: search off, the results, a chosen correction and it in use.
  await page.getByRole('button', { name: 'Headphones', exact: true }).click()
  await expect(page.getByRole('button', { name: 'Turn on search' })).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.getByRole('button', { name: 'Turn on search' }).click()
  await page.getByRole('combobox', { name: 'Search headphones' }).fill('hd 650')
  await page.getByRole('option', { name: /HD 650/ }).click()
  await page.getByRole('button', { name: /^Use on / }).click()
  await expect(page.getByText(/^On for /)).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.getByRole('button', { name: 'Speakers', exact: true }).click()

  await startSurvey(page)
  await expect(page.getByRole('heading', { level: 1, name: 'Ready when you are' })).toBeVisible()
  await expectNoSeriousViolations(page)

  await page.getByRole('button', { name: 'Exit measurement' }).click()
  await page.getByRole('button', { name: 'Keep draft and exit' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()

  // Emulation: idle while system audio is stopped, then with a device playing.
  await page.getByRole('tab', { name: 'Emulation' }).click()
  await expect(page.getByRole('button', { name: 'Start', exact: true })).toBeVisible()
  await expectNoSeriousViolations(page)

  await page.getByRole('button', { name: 'Start', exact: true }).click()
  await page.getByRole('button', { name: 'Car', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'Car', exact: true })).toBeVisible()
  await expectNoSeriousViolations(page)
})

test('Sound > EQ (graph, inspector, Advanced) has no serious or critical violations', async ({
  page,
}) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'EQ' }).click()
  await expect(page.getByTestId('eq-graph')).toBeVisible()
  await expectNoSeriousViolations(page)

  await page.getByTitle(/· EQ library$/).click()
  await expect(page.getByRole('dialog', { name: 'EQ library' })).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: 'Target', exact: true }).click()
  await expect(page.getByTestId('room-target-section')).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.getByRole('button', { name: 'EQ', exact: true }).click()

  await page.getByRole('button', { name: 'Add band' }).click()
  await expect(page.getByTestId('eq-node-0')).toBeVisible()
  await page.getByRole('button', { name: 'Graphic', exact: true }).click()
  await expectNoSeriousViolations(page)
  await page.getByRole('button', { name: 'Text', exact: true }).click()
  await expectNoSeriousViolations(page)
  await page.getByRole('button', { name: 'Parametric', exact: true }).click()

  await page.getByRole('tab', { name: 'Settings' }).click()
  await page.getByRole('button', { name: 'Appearance' }).click()
  await page.getByRole('button', { name: 'Dark', exact: true }).click()
  await expect(page.locator('html')).toHaveAttribute('data-mode', 'dark')
  await page.getByRole('tab', { name: 'EQ' }).click()
  await expect(page.getByTestId('eq-node-0')).toBeVisible()
  await expectNoSeriousViolations(page)
})
