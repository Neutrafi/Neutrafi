import { expect, test, type Page } from '@playwright/test'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'EQ' }).click()
  await expect(page.getByTestId('eq-workspace')).toBeVisible()
  await expect(page.locator('canvas[aria-label="EQ frequency response"]')).toBeVisible()
})

/** Room profiles get the room target library; other corrections get the output's own target. */
async function useFlatProfile(page: Page): Promise<void> {
  await page.getByTestId('profile-chip').click()
  await page.getByRole('menuitemradio', { name: /^Flat/ }).click()
  await expect(page.getByTestId('profile-chip')).toContainText('Flat')
}

test('loads the EQ console with ten graphic bands and flat response', async ({ page }) => {
  await page.getByRole('button', { name: 'Graphic', exact: true }).click()
  await expect(page.getByRole('slider', { name: /Hz gain/ })).toHaveCount(10)
  await expect(page.getByTestId('graphic-value-5')).toHaveText('0.0')
  await expect(page.getByTestId('toast')).toContainText('Preview mode')
})

test('Sound has no second on/off or Preview controls (one main switch)', async ({ page }) => {
  await expect(page.getByRole('switch', { name: 'EQ on' })).toHaveCount(0)
  await expect(page.getByText('Processing')).toHaveCount(0)
  await expect(page.getByRole('button', { name: /system audio/i })).toHaveCount(0)
  await expect(page.getByTestId('audio-toggle')).toHaveCount(0)
  await expect(page.getByTestId('audio-status')).toHaveCount(0)
  await page.getByRole('button', { name: 'Graphic', exact: true }).click()
  await expect(page.getByRole('slider', { name: '1k Hz gain' })).toBeEnabled()
  await expect(page.getByTestId('status-badge')).toContainText('Not running')
})

test('graphic band, preamp auto and reset round-trip through the backend', async ({ page }) => {
  await page.getByRole('button', { name: 'Graphic', exact: true }).click()
  const fader = page.getByRole('slider', { name: '1k Hz gain' })
  await fader.focus()
  await page.keyboard.press('End')
  for (let index = 0; index < 6; index += 1) await page.keyboard.press('PageDown')
  await expect(page.getByTestId('graphic-value-5')).toHaveText('6.0')
  await expect(page.getByText('Suggested −6.0 dB')).toBeVisible()
  await page.getByRole('button', { name: 'Auto' }).click()
  await expect(page.getByLabel('Preamp dB')).toHaveValue('-6.0')
  await page.getByRole('button', { name: 'Reset', exact: true }).click()
  await page.getByRole('button', { name: 'Reset to flat' }).click()
  await expect(page.getByTestId('graphic-value-5')).toHaveText('0.0')
  await expect(page.getByLabel('Preamp dB')).toHaveValue('0.0')
})

test('applies and exports an Equalizer APO configuration', async ({ page }) => {
  const config = `Preamp: -4 dB
GraphicEQ: 31 0; 62 0; 125 0; 250 0; 500 0; 1000 4; 2000 0; 4000 0; 8000 0; 16000 0
Filter: ON PK Fc 1000 Hz Gain 4 dB Q 1.0`
  await page.getByRole('button', { name: 'Text', exact: true }).click()
  await page.getByLabel('Equalizer APO configuration').fill(config)
  await page.getByRole('button', { name: 'Apply APO' }).click()
  await expect(page.getByTestId('toast')).toContainText('Equalizer APO config applied')
  await page.getByRole('button', { name: 'Fill in current EQ' }).click()
  await expect(page.getByLabel('Equalizer APO configuration')).toHaveValue(/Preamp: -4.0 dB/)
  await expect(page.getByLabel('Equalizer APO configuration')).toHaveValue(/Filter: ON PK/)
})

test('the switch on Home starts the system-audio path', async ({ page }) => {
  await page.getByRole('tab', { name: 'Home' }).click()
  await expect(page.getByText('System audio idle')).toBeVisible()
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
})

test('rejects an unsupported APO configuration with a visible error', async ({ page }) => {
  await page.getByRole('button', { name: 'Text', exact: true }).click()
  await page.getByLabel('Equalizer APO configuration').fill('Convolution: ir.wav')
  await page.getByRole('button', { name: 'Apply APO' }).click()
  await expect(page.getByTestId('toast')).toContainText('No supported Equalizer APO commands found')
})

test('the target sub-view computes presets and fine-tune values client-side', async ({ page }) => {
  await useFlatProfile(page)
  await page.getByRole('button', { name: 'Target', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'Flat' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Flat', exact: true })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
  await expect(page.getByText('The correction as it is. The default.')).toBeVisible()

  await page.getByRole('button', { name: /More bass/ }).click()
  await expect(page.getByRole('button', { name: /More bass/ })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
  await expect(page.getByText('+5.0 dB')).toBeVisible()

  const bass = page.getByRole('slider', { name: 'Bass' })
  await bass.focus()
  await page.keyboard.press('Home')
  await expect(page.getByText('−6.0 dB').first()).toBeVisible()
})

test('Target keeps a change as it is made, also after another tab', async ({ page }) => {
  await useFlatProfile(page)
  await page.getByRole('button', { name: 'Target', exact: true }).click()
  await page.getByRole('button', { name: /More bass/ }).click()
  await page.getByRole('tab', { name: 'Home' }).click()
  await expect(page.getByRole('button', { name: 'More bass', exact: true })).toBeVisible()
})

test('Settings > General stops and starts system audio', async ({ page }) => {
  await page.getByRole('tab', { name: 'Home' }).click()
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
  await page.getByTestId('settings-gear').click()
  await page.getByRole('button', { name: 'General' }).click()
  await page.getByRole('button', { name: 'Stop system audio' }).click()
  await expect(page.getByRole('button', { name: 'Start system audio' })).toBeEnabled()
  await page.getByRole('tab', { name: 'Home' }).click()
  await expect(page.getByTestId('audio-start')).toBeVisible()
})

test('loads, renames and deletes in the library at the name of the EQ', async ({ page }) => {
  await page.getByRole('button', { name: 'Add band' }).click()
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  const name = page.getByTitle(/· EQ library$/)
  await expect(name).toBeFocused()
  await name.click()
  const library = page.getByTestId('eq-library')
  await expect(library.getByRole('searchbox', { name: 'Search EQs' })).toBeFocused()

  await library.getByRole('button', { name: /^More actions for / }).click()
  const menu = page.getByRole('menu')
  await expect(menu).toBeInViewport({ ratio: 1 })
  await menu.getByRole('menuitem', { name: 'Rename…' }).click()
  await library.getByRole('textbox').fill('Evening')
  await library.getByRole('textbox').press('Enter')
  await expect(library.getByRole('button', { name: 'Evening', exact: true })).toBeVisible()

  await page.keyboard.press('Escape')
  await expect(library).toHaveCount(0)
  await expect(name).toBeFocused()
  await expect(name).toHaveText('Evening')

  await name.click()
  await library.getByRole('button', { name: 'New EQ' }).click()
  await expect(name).toHaveText('Untitled EQ')
  await name.click()
  await library.getByRole('button', { name: 'Evening', exact: true }).click()
  await expect(name).toHaveText('Evening')

  await name.click()
  await library.getByRole('button', { name: 'More actions for Evening' }).click()
  await page.getByRole('menuitem', { name: 'Delete…' }).click()
  await library.getByRole('button', { name: 'Delete', exact: true }).click()
  await expect(library.getByRole('button', { name: 'Evening', exact: true })).toHaveCount(0)
})

for (const view of ['EQ', 'Target']) {
  test(`${view} is whole without scrolling in the usual window`, async ({ page }) => {
    await page.setViewportSize({ width: 1180, height: 820 })
    await page.getByRole('button', { name: view, exact: true }).click()
    if (view === 'EQ') {
      await page.getByRole('button', { name: 'Add band' }).click()
      const graph = (await page.getByTestId('eq-graph').boundingBox())!
      expect(graph.height).toBeGreaterThan(280)
    } else {
      await expect(page.getByTestId('room-target-bar')).toBeVisible()
    }
    const beyond = () =>
      page.locator('main').evaluate((main) => main.scrollHeight - main.clientHeight)
    await expect.poll(beyond).toBeLessThanOrEqual(0)
  })
}

test('the graph follows the height of the window', async ({ page }) => {
  await page.getByRole('button', { name: 'Add band' }).click()
  const height = async () => (await page.getByTestId('eq-graph').boundingBox())!.height
  await page.setViewportSize({ width: 1180, height: 820 })
  await expect.poll(height).toBeGreaterThan(300)
  const usual = await height()
  await page.setViewportSize({ width: 1180, height: 1000 })
  await expect.poll(height).toBeGreaterThan(usual + 150)
  await page.setViewportSize({ width: 960, height: 560 })
  await expect.poll(height).toBeLessThan(usual)
})
