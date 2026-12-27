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

test('keeps filter actions after the last botanical field', async ({ page }) => {
  await page.goto('/catalogo');
  await page.getByRole('button', { name: 'Filtros botânicos' }).click();
  await page.getByLabel('Cristatação').focus();
  await page.keyboard.press('Tab');
  await expect(page.getByRole('button', { name: 'Limpar', exact: true })).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(page.getByRole('button', { name: 'Filtrar' })).toBeFocused();
});

test('distinguishes a cart load error from a confirmed empty cart', async ({ page }) => {
  await page.route('**/api/v1/cart', (route) =>
    route.fulfill({ json: { items: [], total_units: 0 } }),
  );
  await page.route('**/api/v1/cart', (route) => route.fulfill({ status: 503 }), { times: 1 });
  await page.goto('/carrinho');
  await expect(page.getByTestId('cart-error-banner')).toBeVisible();
  await expect(page.getByTestId('empty-cart-state')).toHaveCount(0);
  await page.getByRole('button', { name: 'Atualizar carrinho' }).click();
  await expect(page.getByTestId('empty-cart-state')).toBeVisible();
  await expect(page.getByTestId('cart-error-banner')).toHaveCount(0);
});

test('only submits the valid quantity displayed on the product page', async ({ page }) => {
  await page.route('**/api/v1/products/lola', (route) =>
    route.fulfill({
      json: {
        id: '33333333-3333-3333-3333-333333333333',
        slug: 'lola',
        commercial_name: 'Echeveria Lola',
        modality: 'STANDARD',
        availability: 'AVAILABLE',
        effective_price: '25.00',
        images: [],
      },
    }),
  );
  await page.route('**/api/v1/cart/items', (route) => route.fulfill({ json: { total_units: 2 } }));
  await page.goto('/produtos/lola');
  const quantity = page.getByRole('spinbutton', { name: 'Quantidade' });
  const add = page.getByTestId('add-to-cart-btn');
  for (const value of ['', '0', '1.5', '21']) {
    await quantity.fill(value);
    await expect(add).toBeDisabled();
    await expect(quantity).toHaveAccessibleDescription(/quantidade inteira/);
  }
  await quantity.fill('20');
  await expect(add).toBeEnabled();
  await quantity.fill('2');
  await expect(page.getByRole('alert')).toHaveCount(0);
  const request = page.waitForRequest('**/api/v1/cart/items');
  await add.click();
  expect((await request).postDataJSON().quantity).toBe(2);
  await expect(page.getByTestId('header-cart-badge')).toHaveText('2');
});
