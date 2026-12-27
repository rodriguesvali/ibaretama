import { expect, test } from '@playwright/test';

test('opens each garden category with the right catalog filter', async ({ page }) => {
  for (const [name, modality] of [
    ['Suculentas avulsas', 'STANDARD'],
    ['Exemplares únicos', 'UNIQUE'],
    ['Kits de suculentas', 'KIT'],
  ]) {
    await page.goto('/');
    const request = page.waitForRequest((req) => {
      const url = new URL(req.url());
      return url.pathname === '/api/v1/products' && url.searchParams.get('modality') === modality;
    });
    await page.getByRole('link', { name, exact: true }).click();
    await request;
    await expect(page.getByLabel('Modalidade')).toHaveValue(modality);
    await page.getByRole('button', { name: 'Limpar', exact: true }).click();
    await expect(page).toHaveURL(/\/catalogo$/);
    await expect(page.getByLabel('Modalidade')).toHaveValue('');
  }
});

test('navigates to stands and search with keyboard-accessible controls', async ({ page }) => {
  await page.goto('/');
  const menu = page.getByRole('button', { name: 'Menu principal' });
  if (page.viewportSize()!.width < 1081) {
    await menu.click();
    await page.keyboard.press('Escape');
    await expect(menu).toBeFocused();
    await menu.click();
  }
  await page.getByRole('link', { name: 'Stands', exact: true }).click();
  await expect(page.locator('#stands')).toBeInViewport();
  await page.getByRole('link', { name: 'Buscar suculentas' }).click();
  await expect(page.getByRole('searchbox')).toBeFocused();
  const filters = page.getByRole('button', { name: 'Filtros botânicos' });
  await expect(page.getByLabel('Família')).toBeHidden();
  await filters.click();
  await expect(page.getByLabel('Família')).toBeVisible();
});
