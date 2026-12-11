import type { Page } from '@playwright/test'

/** Picks an option, by its label, in one of the app's Selects (a combobox and a drawn list, not a browser <select>, so
 * Playwright's selectOption can't reach it): opens the one with this accessible name and clicks the option. */
export async function pick(page: Page, name: string, option: string) {
  await page.getByRole('combobox', { name, exact: true }).click()
  // An option with a description is named by both: its label comes first.
  await page.getByRole('option', { name: new RegExp(`^${option}\\b`) }).click()
}
