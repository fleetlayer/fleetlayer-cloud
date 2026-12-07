import type { Locator, Page } from '@playwright/test'

/** A full-page screenshot for VisualCI, named `<name>.png`, with animations stopped and the caret hidden. It waits for
 * the page's requests to finish first, so a section still loading (a skeleton) can't make two runs differ. `mask`
 * covers what changes from run to run (a date counted from today) with a flat box, in the screenshot only. The page is
 * scrolled to the top and the pointer and focus moved off it first: a sticky header drawn where the page was scrolled
 * to, or a button still hovered or focused from the last click, would differ between runs. */
export async function shot(page: Page, name: string, mask: Locator[] = []) {
  await page.waitForLoadState('networkidle')
  await page.mouse.move(0, page.viewportSize()?.height ?? 0)
  await page.evaluate(async () => {
    window.scrollTo(0, 0)
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur()
    await document.fonts.ready
  })
  await page.screenshot({
    path: `../tmp/e2e/screenshots/${name}.png`,
    fullPage: true,
    animations: 'disabled',
    caret: 'hide',
    mask,
    maskColor: '#9aa4b2',
  })
}
