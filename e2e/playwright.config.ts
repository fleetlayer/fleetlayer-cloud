// The end-to-end tests: the app as built (the Rust server serving the built frontend, as in production), clicked
// through in Chromium. scripts/ci/e2e starts the server and runs them; each test's screenshots go to
// ../tmp/e2e/screenshots, which CI sends to VisualCI as the `e2e` build.
import { defineConfig, devices } from '@playwright/test'

export default defineConfig({
  testDir: 'tests',
  // One server and one database: the tests run in order, each building on the last.
  workers: 1,
  fullyParallel: false,
  forbidOnly: !!process.env.CI,
  // A flaky test fails: no retries hide it.
  retries: 0,
  reporter: process.env.CI ? [['list'], ['github']] : 'list',
  outputDir: '../tmp/e2e/results',
  use: {
    baseURL: process.env.E2E_BASE_URL ?? 'http://127.0.0.1:5160',
    trace: 'retain-on-failure',
    ...devices['Desktop Chrome'],
    viewport: { width: 1280, height: 800 },
    colorScheme: 'light',
    timezoneId: 'UTC',
    locale: 'en-US',
    reducedMotion: 'reduce',
    // Chromium rasterises on the GPU in tiles on several threads, so anti-aliased edges (rounded corners, icons)
    // can come out a shade different between runs on the same machine. Software raster on one thread, one colour
    // profile and greyscale text keep every run's pixels the same.
    launchOptions: {
      args: [
        '--disable-gpu',
        '--force-color-profile=srgb',
        '--disable-partial-raster',
        '--disable-skia-runtime-opts',
        '--disable-lcd-text',
        '--font-render-hinting=none',
        '--num-raster-threads=1',
      ],
    },
  },
})
