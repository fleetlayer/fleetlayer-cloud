import type { Page } from '@playwright/test'

/** A full-page screenshot for VisualCI, named `<name>.png`, with animations stopped and the caret hidden. It waits for
 * the page's requests to finish first, so a section still loading (a skeleton) can't make two runs differ. */
export async function shot(page: Page, name: string) {
  await page.waitForLoadState('networkidle')
  await page.evaluate(() => document.fonts.ready)
  await page.screenshot({
    path: `../tmp/e2e/screenshots/${name}.png`,
    fullPage: true,
    animations: 'disabled',
    caret: 'hide',
  })
}
