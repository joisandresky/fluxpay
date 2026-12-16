import path from 'node:path';
import { expect, test } from '@playwright/test';

const MOCK = 'http://127.0.0.1:18080';
const PASSWORD = 'sandbox-password-123';
const OUT = path.resolve(process.cwd(), '../docs/screenshots');

async function capture(page: import('@playwright/test').Page, name: string) {
	await page.waitForLoadState('networkidle');
	await expect(page.locator('h1').first()).toBeVisible();
	await page.screenshot({ path: path.join(OUT, name), fullPage: false });
}

test('capture dashboard screenshots for public documentation', async ({ page, request }) => {
	const email = `shots-${Date.now()}-${Math.random().toString(36).slice(2, 8)}@example.test`;
	await page.setViewportSize({ width: 1440, height: 960 });
	await page.goto('/login');
	await page.getByRole('link', { name: 'Create an account' }).click();
	await expect(page).toHaveURL(/\/register$/);
	await page.getByLabel('Email').fill(email);
	await page.getByLabel('Password').fill(PASSWORD);
	await page.getByRole('button', { name: 'Create account' }).click();
	await expect(page.getByText('Account created. Sign in with your new credentials.')).toBeVisible();
	await page.getByLabel('Password').fill(PASSWORD);
	await page.getByRole('button', { name: 'Sign in' }).click();
	await expect(page).toHaveURL(/\/onboarding$/);
	await page.getByLabel('Merchant name').fill('Demo Shop');
	await page.getByLabel('Business email').fill(`demo-shop-${Date.now()}@example.test`);
	await page.getByRole('button', { name: 'Create merchant' }).click();
	await expect(page).toHaveURL(/\/dashboard$/);

	await page.getByRole('link', { name: 'API Keys' }).click();
	await page.getByRole('button', { name: 'Create key' }).first().click();
	await page.getByRole('dialog').getByText('payments:write', { exact: true }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Create key' }).click();
	const dialog = page.getByRole('dialog');
	const token = (await dialog.locator('code').innerText()).trim();
	await dialog.getByRole('button', { name: 'I have saved it' }).click();

	const create = await request.post('/api/v1/payments', {
		headers: { Authorization: `Bearer ${token}`, 'Idempotency-Key': 'shot-payment-1' },
		data: { order_ref: 'demo-order-001', amount: 150000, currency: 'IDR', capture_mode: 'AUTOMATIC', description: 'Demo purchase' }
	});
	const payment = (await create.json()).data;
	await request.post(`${MOCK}/__test/capture/${payment.id}`);

	await page.goto('/dashboard');
	await capture(page, '01-dashboard.png');
	await page.goto('/payments');
	await expect(page.getByRole('link', { name: 'demo-order-001', exact: true })).toBeVisible();
	await capture(page, '02-payments.png');
	await page.getByRole('link', { name: 'demo-order-001', exact: true }).click();
	await expect(page.getByRole('heading', { name: 'demo-order-001' })).toBeVisible();
	await capture(page, '03-payment-detail.png');
	await page.goto('/balances');
	await capture(page, '04-balances.png');
	await page.goto('/settings/webhooks');
	await capture(page, '05-webhooks.png');
	await page.goto('/ops/login');
	await capture(page, '06-ops-login.png');
});
