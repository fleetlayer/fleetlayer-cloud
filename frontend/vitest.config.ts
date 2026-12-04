import { defineConfig } from 'vitest/config'
import react from '@vitejs/plugin-react'

// Component tests. `pnpm test` runs `vitest run -u`: the snapshot files are written fresh and gitignored.
export default defineConfig({
  plugins: [react()],
  test: {
    environment: 'jsdom',
    include: ['src/**/*.test.{ts,tsx}'],
  },
})
