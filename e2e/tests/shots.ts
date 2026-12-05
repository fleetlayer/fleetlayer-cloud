import type { Page } from '@playwright/test'

/** A full-page screenshot for VisualCI, named `<name>.png`, with animations stopped and the caret hidden. */
export async function shot(page: Page, name: string) {
  await page.evaluate(() => document.fonts.ready)
  await page.screenshot({
    path: `../tmp/e2e/screenshots/${name}.png`,
    fullPage: true,
    animations: 'disabled',
    caret: 'hide',
  })
}
