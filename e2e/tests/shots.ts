import type { Locator, Page } from '@playwright/test'
import { checkA11y } from './a11y'

/** A full-page screenshot for VisualCI, named `<name>.png`, with animations stopped and the caret hidden. It waits for
 * the page's requests to finish first, so a section still loading (a skeleton) can't make two runs differ. `mask`
 * covers what changes from run to run (a date counted from today) with a flat box, in the screenshot only, its text
 * swapped for a fixed one meanwhile so its length can't move the layout (a table column's width). The page is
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
  // Every page worth a screenshot is worth an accessibility check, before anything is masked
  await checkA11y(page, name)
  // The masked elements are tagged first (a locator that filters on their text wouldn't find them once it's swapped).
  // Their own text nodes wait aside in the page and go back afterwards: the same objects, so React's references to
  // them still hold and the page goes on working.
  for (const m of mask) await m.evaluateAll((els) => els.forEach((el) => el.setAttribute('data-e2e-masked', '')))
  const masked = page.locator('[data-e2e-masked]')
  await masked.evaluateAll((els) => {
    const kept = new Map(els.map((el) => [el, Array.from(el.childNodes)]))
    Object.assign(window, { e2eMasked: kept })
    for (const el of els) el.textContent = 'Masked'
  })
  try {
    await page.screenshot({
      path: `../tmp/e2e/screenshots/${name}.png`,
      fullPage: true,
      animations: 'disabled',
      caret: 'hide',
      mask: mask.length ? [masked] : [],
      maskColor: '#9aa4b2',
    })
  } finally {
    await masked.evaluateAll((els) => {
      const kept = (window as unknown as { e2eMasked?: Map<Element, Node[]> }).e2eMasked
      for (const el of els) {
        el.replaceChildren(...(kept?.get(el) ?? []))
        el.removeAttribute('data-e2e-masked')
      }
    })
  }
}

/** A screenshot of one part of the page for VisualCI, named `<name>.png`, as `shot()` takes a whole page. */
export async function shotOf(part: Locator, name: string) {
  await part.page().waitForLoadState('networkidle')
  await part.screenshot({ path: `../tmp/e2e/screenshots/${name}.png`, animations: 'disabled', caret: 'hide' })
}

/** `shot()`, then the same page again at a phone's width (`<name>-phone`, 390 px) and in the dark theme
 * (`<name>-dark`), as phone-dark.spec.ts takes the pages a fresh session can open: for a page reached only by a
 * link, such as an email's. The page is put back as it was afterwards. */
export async function shotEveryLook(page: Page, name: string) {
  await shot(page, name)
  const size = page.viewportSize()
  await page.setViewportSize({ width: 390, height: 844 })
  await shot(page, `${name}-phone`)
  if (size) await page.setViewportSize(size)
  await page.emulateMedia({ colorScheme: 'dark' })
  await shot(page, `${name}-dark`)
  await page.emulateMedia({ colorScheme: 'light' })
}
