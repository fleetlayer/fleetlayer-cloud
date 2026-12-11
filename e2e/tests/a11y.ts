import AxeBuilder from '@axe-core/playwright'
import { type Page, expect } from '@playwright/test'

/** The WCAG 2.1 A and AA rules axe checks. */
const TAGS = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa']

/** Fails on any serious or critical accessibility problem axe finds on the page as it is now, naming each rule and
 * the first few elements it found it on. Moderate and minor ones are left to review. `skip` names rules a shot's
 * caller turns off, each with the reason at the call. */
export async function checkA11y(page: Page, name: string, skip: string[] = []) {
  const { violations } = await new AxeBuilder({ page }).withTags(TAGS).disableRules(skip).analyze()
  const found = violations
    .filter((v) => v.impact === 'serious' || v.impact === 'critical')
    .map((v) => {
      const where = v.nodes.slice(0, 3).map((n) => `    ${n.target.join(' ')}: ${n.failureSummary?.split('\n')[1]?.trim() ?? ''}`)
      return `${v.id} (${v.impact}): ${v.help}\n${where.join('\n')}`
    })
  expect(found, `accessibility problems on ${name}`).toEqual([])
}
