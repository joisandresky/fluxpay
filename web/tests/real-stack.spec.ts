import { expect, test } from '@playwright/test';

const EMAIL = process.env.FLUXPAY_OWNER_EMAIL ?? 'owner@fluxpay.test';
const VIEWER = process.env.FLUXPAY_VIEWER_EMAIL ?? 'viewer@fluxpay.test';
const PASSWORD = process.env.FLUXPAY_DEMO_PASSWORD ?? 'fluxpay-demo-password';
const OPERATOR = process.env.FLUXPAY_OPERATOR_TOKEN ?? 'fluxpay-local-operator-token-0123456789abcdef';

async function login(page: import('@playwright/test').Page, email: string) {
	await page.goto('/login');
	await page.getByLabel('Email').fill(email);
	await page.getByLabel('Password').fill(PASSWORD);
	await page.getByRole('button', { name: 'Sign in' }).click();
	await expect(page).toHaveURL(/\/dashboard$/);
	await expect(page.getByRole('heading', { name: 'Dashboard' })).toBeVisible();
}

test('compose stack: seeded owner sees dashboard, payments, webhooks and API reference', async ({ page }) => {
	await login(page, EMAIL);
	await expect(page.getByLabel('Active merchant')).toContainText('Demo Shop');

	for (const path of ['/dashboard', '/payments', '/refunds', '/balances', '/ledger', '/settlements', '/payouts']) {
		await page.goto(path);
		await expect(page.locator('h1').first()).toBeVisible();
		await expect(page.locator('#main-content')).not.toContainText('Internal Server Error');
	}

	await page.goto('/payments');
	await expect(page.getByRole('link', { name: /demo-order/ }).first()).toBeVisible();

	const orderRef = `real-dash-${Date.now()}`;
	await page.getByRole('button', { name: 'New payment' }).click();
	const dialog = page.getByRole('dialog');
	await dialog.getByLabel('Order reference').fill(orderRef);
	await dialog.getByLabel('Amount (IDR)').fill('175000');
	await dialog.getByRole('button', { name: 'Create payment' }).click();
	await expect(dialog.getByText('Payment intent created')).toBeVisible();
	await expect(dialog.getByRole('link', { name: 'Open checkout' })).toHaveAttribute('href', /\/checkout\//);
	await dialog.getByRole('button', { name: 'Done' }).click();
	await expect(page.getByRole('link', { name: orderRef, exact: true })).toBeVisible();

	await page.goto('/settings/webhooks');
	await expect(page.getByRole('heading', { name: /Webhook/i }).first()).toBeVisible();

	await page.goto('/settings/api-reference');
	await expect(page.getByRole('heading', { name: 'API reference' })).toBeVisible();
	await expect(page.getByRole('button', { name: /Copy Create payment intent curl/ }).first()).toBeVisible();

	// Real API call through the web same-origin proxy using the session cookie.
	const me = await page.evaluate(async () => {
		const response = await fetch('/api/v1/me');
		return { status: response.status, body: await response.json() };
	});
	expect(me.status).toBe(200);
	expect(me.body.data.email).toBe(EMAIL);
});

test('compose stack: seeded viewer is read-only and operator console works with real token', async ({ page, browser }) => {
	const viewerContext = await browser.newContext({ baseURL: process.env.REAL_STACK_URL ?? 'http://localhost:5173' });
	const viewerPage = await viewerContext.newPage();
	await login(viewerPage, VIEWER);
	await expect(viewerPage.getByText('Viewer · read-only')).toBeVisible();
	await viewerPage.goto('/payouts');
	await expect(viewerPage.getByText('Viewer access is read-only')).toBeVisible();
	await expect(viewerPage.getByRole('button', { name: 'Request payout' })).toHaveCount(0);
	await viewerPage.goto('/settings/api-keys');
	await expect(viewerPage.getByText('Owner membership required')).toBeVisible();
	await viewerContext.close();

	await page.goto('/ops/login');
	await page.getByLabel('Operator token').fill('wrong-token');
	await page.getByRole('button', { name: 'Continue to operators' }).click();
	await expect(page.getByText('Invalid operator token.')).toBeVisible();
	await page.getByLabel('Operator token').fill(OPERATOR);
	await page.getByRole('button', { name: 'Continue to operators' }).click();
	await expect(page).toHaveURL(/\/ops\/providers$/);
	await expect(page.getByText('psp-a').first()).toBeVisible();
	await page.goto('/ops/jobs');
	await expect(page.getByRole('heading', { name: 'Jobs' })).toBeVisible();
	await page.goto('/ops/audit');
	await expect(page.getByRole('heading', { name: 'Audit log' })).toBeVisible();
	const storage = await page.evaluate(() => JSON.stringify({ ...localStorage }) + JSON.stringify({ ...sessionStorage }) + document.cookie);
	expect(storage).not.toContain(OPERATOR);
});
