import { defineConfig } from 'vitest/config'
import react from '@vitejs/plugin-react'

// Component tests. `pnpm test` runs `vitest run -u`: the snapshot files are written fresh and gitignored.
//
// Coverage (`pnpm test --coverage`, as CI runs it) counts every source file, tested or not, and fails below the floor in
// `thresholds`. The floor sits just under what main measures: raise it when coverage goes up, never lower it to get a
// change through (write the tests instead).
export default defineConfig({
  plugins: [react()],
  test: {
    environment: 'jsdom',
    include: ['src/**/*.test.{ts,tsx}'],
    coverage: {
      provider: 'v8',
      include: ['src/**/*.{ts,tsx}'],
      exclude: ['src/**/*.test.{ts,tsx}', 'src/bindings/**', 'src/main.tsx', 'src/**/*.d.ts'],
      reporter: ['text-summary'],
      thresholds: { lines: 27, statements: 26, branches: 25, functions: 16 },
    },
  },
})
