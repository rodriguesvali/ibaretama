import { defineConfig, devices } from '@playwright/test';

/**
 * ADR-018 / UX-05 / FIN-02: Critical E2E test suite for Ibaretama (360px mobile & desktop).
 * Run against a running local/staging stack:
 *   BASE_URL=http://localhost:4200 npx playwright test --config=playwright.config.ts
 */
export default defineConfig({
  testDir: './e2e',
  timeout: 30_000,
  fullyParallel: true,
  retries: process.env['CI'] ? 1 : 0,
  reporter: [['list']],
  webServer: process.env['BASE_URL']
    ? undefined
    : {
        command: 'npm start -- --host localhost',
        url: 'http://localhost:4200',
        reuseExistingServer: !process.env['CI'],
        timeout: 60_000,
      },
  use: {
    baseURL: process.env['BASE_URL'] ?? 'http://localhost:4200',
    trace: 'retain-on-failure',
    locale: 'pt-BR',
    timezoneId: 'America/Sao_Paulo',
  },
  projects: [
    {
      name: 'mobile-360px',
      use: {
        ...devices['Pixel 5'],
        viewport: { width: 360, height: 800 },
      },
    },
    {
      name: 'desktop-chrome',
      use: { ...devices['Desktop Chrome'] },
    },
  ],
});
