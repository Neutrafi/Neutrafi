import { expect, test } from '@playwright/test'
import { clickLike, haveRoom, installCursor, record, zoomOut, zoomTo } from './record'

test('mixer', async ({ page }) => {
  await installCursor(page)
  await haveRoom(page)
  // The preview shows the mixer only with its own interface connected.
  await page.goto('/?outputs=mixer')
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
  await page.getByRole('tab', { name: 'Outputs' }).click()

  const view = page.getByRole('button', { name: 'Mixer' })
  const mixes = page.getByRole('group', { name: 'Mix', exact: true })
  const level = page.getByRole('textbox', { name: 'Mic 1 in Speakers mix level in dB' })
  const mute = page.getByRole('button', { name: 'Mute Mic 1 in Speakers mix' })
  const phones = page.getByRole('combobox', { name: 'Headphones play' })
  const restore = page.getByRole('button', { name: 'Restore last mix' })
  await expect(view).toBeVisible()

  await record(page, 'mixer', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, view, { scale: 1.8, say: 'Open Mixer' })
    await clickLike(page, view)
    await expect(level).toBeVisible()
    await zoomOut(page)

    await zoomTo(page, mixes, { scale: 1.7, say: 'Choose a mix' })
    await zoomTo(page, level, { scale: 1.8, say: 'Type a level for a source' })
    await clickLike(page, level)
    await level.fill('-12')
    await level.press('Enter')
    await zoomTo(page, mute, { scale: 1.8, say: 'Press M to mute it' })
    await clickLike(page, mute)
    await expect(mute).toHaveAttribute('aria-pressed', 'true')
    await zoomOut(page)

    await zoomTo(page, phones, { scale: 1.6, say: 'Choose what the headphones play' })
    await page.waitForTimeout(500)
    await phones.selectOption({ label: 'Cue A' })
    await page.waitForTimeout(900)
    await zoomTo(page, restore, { scale: 1.7, say: 'Send your last mix again' })
    await clickLike(page, restore)
    await zoomOut(page)
    await page.waitForTimeout(500)
  })
})
