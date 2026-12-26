import AxeBuilder from '@axe-core/playwright'
import { expect, test, type Page } from '@playwright/test'

/** What a screen reader and the keyboard need, on the page that is open now. */
async function accessible(page: Page) {
  const { violations } = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze()
  expect(violations.map(({ id, nodes }) => `${id}: ${nodes[0]?.html}`)).toEqual([])
}

const dialog = (page: Page, name: string) => page.getByRole('dialog', { name })

async function signIn(page: Page) {
  await page.getByRole('tab', { name: 'Settings' }).click()
  await page.getByRole('button', { name: 'Sync', exact: true }).click()
  await page.getByRole('button', { name: 'Use your own server…' }).click()
  await page.getByLabel('Address').fill('sync.mira.home')
  await page.getByRole('button', { name: 'Check' }).click()
  await expect(page.getByText('Mira’s server')).toBeVisible()
  await accessible(page)
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
  await expect(dialog(page, 'Finish in your browser')).toBeVisible()
}

test('the first computer: address, browser, recovery key, every day, out again', async ({
  page,
}) => {
  await page.goto('/?mockSync=off')
  await signIn(page)

  const key = dialog(page, 'Save your recovery key')
  await expect(key).toBeVisible()
  await expect(page.getByTestId('recovery-key')).toHaveCount(0)
  await key.getByRole('button', { name: 'Show the key' }).click()
  await expect(page.getByTestId('recovery-key')).toHaveText(
    /^K7QM 2XPD 9R4T HW3E\s*6BNA V8YC 5JZG$/,
  )
  await accessible(page)
  await key.getByRole('button', { name: 'Done' }).click()
  await expect(key).toBeHidden()

  await expect(page.getByTestId('sync-status')).toContainText('Up to date')
  await accessible(page)
  await page.getByRole('button', { name: 'Sign out', exact: true }).click()
  await dialog(page, 'Sign out on this computer?')
    .getByRole('button', { name: 'Sign out', exact: true })
    .click()
  await expect(page.getByRole('button', { name: 'Use your own server…' })).toBeVisible()
})

test('the second computer: the same number, both sounds, the outputs', async ({ page }) => {
  await page.goto('/?mockSync=second')
  await signIn(page)
  await expect(dialog(page, 'Let this Mac in')).toBeVisible()

  const same = dialog(page, 'Is it the same number?')
  await expect(same.getByTestId('sync-number')).toHaveText('482 913')
  await expect(same.getByRole('button', { name: 'No, stop' })).toBeFocused()
  await accessible(page)
  await same.getByRole('button', { name: 'It is the same' }).click()
  await expect(dialog(page, 'Answer on the other computer too')).toBeVisible()

  const bring = dialog(page, 'Bring your sound to this Mac')
  await expect(bring).toBeVisible()
  await accessible(page)
  await bring.getByRole('button', { name: 'Start sync' }).click()

  const outputs = dialog(page, 'Which sound for which output?')
  await expect(outputs.getByLabel('Sound for Main Output')).toHaveValue('offer-1')
  await accessible(page)
  await outputs.getByRole('button', { name: 'Use these' }).click()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(page.getByTestId('sync-status')).toContainText('Up to date')
  await expect(page.getByRole('switch', { name: 'Sync app settings' })).not.toBeChecked()
})

test('the smallest window and large text show every button', async ({ page }) => {
  // 590 × 410 is the smallest window; 640 × 400 is what 200 % text leaves of a common one.
  for (const [width, height] of [
    [590, 410],
    [640, 400],
  ]) {
    await page.setViewportSize({ width, height })
    for (const [state, button] of [
      ['first-contact', 'Start sync'],
      ['compare', 'It is the same'],
      ['join-compare', 'Same number, let it in'],
      ['deleted-in-use', 'Keep'],
      ['locked', 'I have neither…'],
    ]) {
      await page.goto(`/?mockSync=${state}`)
      const target = page.getByRole('button', { name: button, exact: true })
      await target.scrollIntoViewIfNeeded()
      await expect(target, `${state} at ${width}`).toBeInViewport({ ratio: 1 })
    }
    await page.goto('/?mockSync=long-names')
    await expect(page.getByTestId('sync-notice')).toBeVisible()
    await page.getByRole('tab', { name: 'Settings' }).click()
    await page.getByRole('button', { name: 'Sync', exact: true }).click()
    await expect(page.getByTestId('sync-status')).toBeVisible()
    const over = await page.evaluate(() =>
      [...document.querySelectorAll('[data-testid="settings-sync"] *')]
        .filter((element) => element.getBoundingClientRect().right > window.innerWidth + 1)
        .map((element) => element.outerHTML.slice(0, 100)),
    )
    expect(over).toEqual([])
  }
})
