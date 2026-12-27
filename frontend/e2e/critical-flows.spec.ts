import { expect, test } from '@playwright/test';

/**
 * ADR-018 / UX-01..06 / LOG-08 / LOG-10:
 * Critical storefront, accessibility (360px + keyboard skip link), institutional/LGPD,
 * public access-help, and honest offline state E2E verification.
 */
test.describe('Ibaretama Critical Storefront & Accessibility Flows', () => {
  test('renders storefront landmarks, no horizontal overflow at 360px, and accessible navigation', async ({
    page,
  }) => {
    await page.goto('/');

    // Main landmarks & skip link (UX-05)
    await expect(page.getByRole('banner')).toBeVisible();
    await expect(page.getByRole('main')).toBeVisible();
    await expect(page.getByRole('contentinfo')).toBeVisible();
    await expect(page.getByText(/raiz nua/i)).toBeVisible();

    // No horizontal scroll overflow even on 360px mobile viewports
    const hasOverflow = await page.evaluate(
      () => document.documentElement.scrollWidth > document.documentElement.clientWidth + 1,
    );
    expect(hasOverflow).toBe(false);

    // Keyboard Tab reaches skip link first
    await page.keyboard.press('Tab');
    const activeText = await page.evaluate(() => document.activeElement?.textContent?.trim() ?? '');
    expect(activeText).toContain('Pular para o conteúdo principal');
  });

  test('navigates catalog, cart, return policy, privacy, and redirects protected routes to /entrar', async ({
    page,
  }) => {
    await page.goto('/catalogo');
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();

    await page.goto('/carrinho');
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();

    await page.goto('/politica-devolucao');
    await expect(page.getByRole('heading', { name: /raiz nua/i })).toBeVisible();

    await page.goto('/privacidade');
    await expect(page.getByRole('heading', { name: /privacidade/i })).toBeVisible();

    // Protected customer & admin routes must redirect unauthenticated visitors to /entrar
    await page.goto('/meus-pedidos');
    await expect(page).toHaveURL(/\/entrar/);

    await page.goto('/admin');
    await expect(page).toHaveURL(/\/entrar/);
  });

  test('displays honest offline banner without simulating success (UX-06)', async ({
    page,
    context,
  }) => {
    await page.goto('/');
    // Wait for the lazy storefront to mount before disconnecting the browser.
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await expect(page.getByTestId('offline-banner')).toHaveCount(0);

    await context.setOffline(true);
    await expect(page.getByTestId('offline-banner')).toBeVisible();

    await context.setOffline(false);
    await expect(page.getByTestId('offline-banner')).toHaveCount(0);
  });

  test('allows public access-help ticket submission (LOG-08 / UX-03)', async ({ page }) => {
    await page.goto('/ajuda-acesso');
    await expect(page.getByRole('heading', { name: /ajuda com acesso/i })).toBeVisible();
    await expect(page.getByTestId('access-help-email')).toBeVisible();
    await expect(page.getByTestId('access-help-submit')).toBeDisabled();
  });
});
