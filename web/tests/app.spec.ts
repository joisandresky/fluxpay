import { expect, test, type Page } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';

const MOCK = 'http://127.0.0.1:18080';
function summary(results: Awaited<ReturnType<AxeBuilder['analyze']>>): string[] {
	return results.violations.flatMap((violation) =>
		violation.nodes.map(
			(node) => `${violation.id} [${node.target.join(' ')}] ${node.html.slice(0, 300)} ${node.failureSummary?.replaceAll('\n', ' | ')}`
		)
	);
}

const PASSWORD = 'sandbox-password-123';

function uniqueEmail(prefix: string): string {
	return `${prefix}-${Date.now()}-${Math.random().toString(36).slice(2, 8)}@example.test`;
}

async function registerAndLogin(page: Page, email: string) {
	await page.goto('/register');
	await page.getByLabel('Email').fill(email);
	await page.getByLabel('Password').fill(PASSWORD);
	await page.getByRole('button', { name: 'Create account' }).click();
	await expect(page).toHaveURL(/\/login\?/);
	await expect(page.getByText('Account created. Sign in with your new credentials.')).toBeVisible();
	await page.getByLabel('Password').fill(PASSWORD);
	await page.getByRole('button', { name: 'Sign in' }).click();
}

async function onboard(page: Page, name = 'E2E Shop') {
	await expect(page).toHaveURL(/\/onboarding$/);
	await page.getByLabel('Merchant name').fill(name);
	await page.getByLabel('Business email').fill(uniqueEmail('shop'));
	await page.getByRole('button', { name: 'Create merchant' }).click();
	await expect(page).toHaveURL(/\/dashboard$/);
	await expect(page.getByRole('heading', { name: 'Dashboard' })).toBeVisible();
	await expect(page.getByLabel('Active merchant')).toContainText(name);
}

async function createFullApiKey(page: Page): Promise<string> {
	await page.getByRole('link', { name: 'API Keys' }).click();
	await expect(page).toHaveURL(/\/settings\/api-keys$/);
	await page.getByRole('button', { name: 'Create key' }).first().click();
	await page.getByRole('dialog').getByText('payments:write', { exact: true }).click();
	await page.getByRole('dialog').getByRole('button', { name: 'Create key' }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog.getByText('API key created')).toBeVisible();
	const token = (await dialog.locator('code').innerText()).trim();
	await dialog.getByRole('button', { name: 'I have saved it' }).click();
	expect(token).toContain('fp_test_');
	return token;
}

test('owner completes dashboard journey: payment, refund, balances, ledger, settlement, payout', async ({ page, request }) => {
	const email = uniqueEmail('owner');
	await registerAndLogin(page, email);
	await onboard(page);
	const token = await createFullApiKey(page);

	const createRes = await request.post('/api/v1/payments', {
		headers: { Authorization: `Bearer ${token}`, 'Idempotency-Key': 'e2e-create-1' },
		data: { order_ref: 'e2e-order-1', amount: 150000, currency: 'IDR', capture_mode: 'AUTOMATIC', description: 'E2E purchase' }
	});
	expect(createRes.status()).toBe(201);
	const created = (await createRes.json()).data;
	expect(created.status).toBe('REQUIRES_PAYMENT');
	expect((await request.post(`${MOCK}/__test/capture/${created.id}`)).status()).toBe(200);

	await page.getByRole('link', { name: 'Payments' }).first().click();
	await expect(page).toHaveURL(/\/payments$/);
	await page.getByRole('button', { name: 'Refresh' }).click();
	await expect(page.getByRole('link', { name: 'e2e-order-1', exact: true })).toBeVisible();
	await page.getByRole('link', { name: 'e2e-order-1', exact: true }).click();
	await expect(page.getByRole('heading', { name: 'e2e-order-1' })).toBeVisible();
	await expect(page.getByText('Attempts', { exact: true })).toBeVisible();
	await expect(page.getByText('Captured').first()).toBeVisible();

	await page.getByLabel('Amount (IDR)').fill('50000');
	await page.getByLabel(/Reason/).fill('e2e refund');
	await page.getByRole('button', { name: 'Request refund' }).click();
	await expect(page.getByText('Refund requested')).toBeVisible();
	await page.waitForTimeout(900);

	await page.getByRole('link', { name: 'Refunds' }).click();
	await expect(page).toHaveURL(/\/refunds$/);
	await page.getByRole('button', { name: 'Refresh' }).click();
	await expect(page.getByText('Succeeded').first()).toBeVisible();

	await page.getByRole('link', { name: 'Balances' }).click();
	await expect(page.getByRole('heading', { name: 'Balances' })).toBeVisible();
	await expect(page.getByText('100.000').first()).toBeVisible();

	await page.getByRole('link', { name: 'Ledger' }).click();
	await expect(page.getByRole('heading', { name: 'Ledger' })).toBeVisible();
	await expect(page.getByText('CAPTURE').first()).toBeVisible();
	const downloadPromise = page.waitForEvent('download');
	await page.getByRole('button', { name: 'Export CSV' }).click();
	const download = await downloadPromise;
	expect(download.suggestedFilename()).toBe('fluxpay-ledger.csv');

	const merchantId = await page.evaluate(async () => {
		const res = await fetch('/api/v1/me');
		const body = await res.json();
		return body.data.memberships[0].merchant_id as string;
	});
	expect((await request.post(`${MOCK}/__test/settle/${merchantId}`)).status()).toBe(200);

	await page.getByRole('link', { name: 'Settlements' }).click();
	await expect(page.getByRole('heading', { name: 'Settlements' })).toBeVisible();
	await page.getByRole('button', { name: 'Refresh' }).click();
	await expect(page.getByText('Succeeded').first()).toBeVisible();
	await expect(page.getByText('psp-a').first()).toBeVisible();

	await page.getByRole('link', { name: 'Payouts' }).click();
	await expect(page.getByRole('heading', { name: 'Payouts' })).toBeVisible();
	await page.getByLabel('Amount (IDR)').fill('40000');
	await page.getByRole('button', { name: 'Request payout' }).click();
	await expect(page.getByText('Payout requested')).toBeVisible();
	await expect(page.getByText('Succeeded').first()).toBeVisible({ timeout: 12_000 });
	await expect(page.getByText('60.000').first()).toBeVisible();
});

test('settings, webhooks, routing and viewer read-only enforcement', async ({ page, browser, request }) => {
	const ownerEmail = uniqueEmail('owner-settings');
	const viewerEmail = uniqueEmail('viewer');
	await request.post(`${MOCK}/api/v1/auth/register`, { data: { email: viewerEmail, password: PASSWORD } });

	await registerAndLogin(page, ownerEmail);
	await onboard(page, 'Settings Shop');

	await page.getByRole('link', { name: 'Team' }).click();
	await expect(page.getByRole('heading', { name: 'Team' })).toBeVisible();
	await page.getByLabel('Existing account email').fill(viewerEmail);
	await page.getByRole('button', { name: 'Add viewer' }).click();
	await expect(page.getByText('Viewer added')).toBeVisible();
	await expect(page.getByRole('cell', { name: viewerEmail })).toBeVisible();

	await page.getByRole('link', { name: 'Webhooks' }).click();
	await expect(page.getByRole('heading', { name: 'Webhooks' })).toBeVisible();
	await page.getByRole('button', { name: 'Add endpoint' }).first().click();
	await page.getByLabel('Endpoint URL').fill('http://127.0.0.1:9090/hook');
	await page.getByRole('dialog').getByRole('button', { name: 'Create endpoint' }).click();
	const secretDialog = page.getByRole('dialog');
	await expect(secretDialog.getByText('Webhook signing secret')).toBeVisible();
	const secret = (await secretDialog.locator('code').innerText()).trim();
	expect(secret).toContain('whsec_');
	await secretDialog.getByRole('button', { name: 'I have saved it' }).click();
	await expect(page.getByText('http://127.0.0.1:9090/hook')).toBeVisible();

	await page.getByRole('tab', { name: 'Deliveries' }).click();
	const deliveriesPanel = page.locator('[data-slot="tabs-content"]:visible');
	await expect(deliveriesPanel.getByText('payment.succeeded').first()).toBeVisible();
	await expect(deliveriesPanel.getByText('Failed').first()).toBeVisible();
	await deliveriesPanel.getByRole('button', { name: 'Replay' }).first().click();
	await page.getByRole('alertdialog').getByRole('button', { name: 'Queue replay' }).click();
	await expect(page.getByText('Webhook replay queued')).toBeVisible();
	await expect(deliveriesPanel.getByText('Pending').first()).toBeVisible();

	await page.getByRole('tab', { name: 'Endpoints' }).click();
	await page.getByRole('button', { name: 'Send test' }).first().click();
	await expect(page.getByText('Test event queued')).toBeVisible();
	await page.getByRole('tab', { name: 'Deliveries' }).click();
	await expect(page.locator('[data-slot="tabs-content"]:visible').getByText('webhook.test').first()).toBeVisible();
	await page.getByRole('tab', { name: 'Endpoints' }).click();
	await page.getByRole('button', { name: 'Rotate secret' }).click();
	await page.getByRole('alertdialog').getByRole('button', { name: 'Rotate secret' }).click();
	await expect(page.getByRole('dialog').getByText('New webhook signing secret')).toBeVisible();
	await page.getByRole('dialog').getByRole('button', { name: 'I have saved it' }).click();

	await page.getByRole('link', { name: 'Routing' }).click();
	await expect(page.getByRole('heading', { name: 'Routing' })).toBeVisible();
	await expect(page.getByText('Environment defaults')).toBeVisible();
	await expect(page.getByText('psp-a').first()).toBeVisible();
	await page.getByLabel('Priority for psp-b').fill('1');
	await page.getByRole('button', { name: 'Save routing' }).click();
	await expect(page.getByText('Routing updated')).toBeVisible();
	await expect(page.getByText('version 2', { exact: true })).toBeVisible();
	await expect(page.getByText('Merchant rules')).toBeVisible();

	// Viewer context sees read-only surfaces and no mutation controls.
	const viewerContext = await browser.newContext({ baseURL: 'http://127.0.0.1:4173' });
	const viewerPage = await viewerContext.newPage();
	await viewerPage.goto('/login');
	await viewerPage.getByLabel('Email').fill(viewerEmail);
	await viewerPage.getByLabel('Password').fill(PASSWORD);
	await viewerPage.getByRole('button', { name: 'Sign in' }).click();
	await expect(viewerPage).toHaveURL(/\/dashboard$/);
	await expect(viewerPage.getByText('Viewer · read-only')).toBeVisible();

	await viewerPage.goto('/payouts');
	await expect(viewerPage.getByText('Viewer access is read-only')).toBeVisible();
	await expect(viewerPage.getByRole('button', { name: 'Request payout' })).toHaveCount(0);

	await viewerPage.goto('/payments');
	await expect(viewerPage.getByText('Viewer access is read-only')).toBeVisible();
	await expect(viewerPage.getByRole('button', { name: 'New payment' })).toHaveCount(0);

	await viewerPage.goto('/settings/api-keys');
	await expect(viewerPage.getByText('Owner membership required')).toBeVisible();
	await expect(viewerPage.getByRole('button', { name: 'Create key' })).toHaveCount(0);

	await viewerPage.goto('/settings/routing');
	await expect(viewerPage.getByText('Viewer access is read-only')).toBeVisible();
	await expect(viewerPage.getByRole('button', { name: 'Save routing' })).toHaveCount(0);

	await viewerPage.goto('/settings/webhooks');
	await expect(viewerPage.getByText('Owner membership required')).toBeVisible();

	await viewerContext.close();
});

test('operator console: login validation, faults, jobs, reconciliation and audit without client token exposure', async ({ page }) => {
	await page.goto('/ops/login');
	await page.getByLabel('Operator token').fill('wrong-token');
	await page.getByRole('button', { name: 'Continue to operators' }).click();
	await expect(page.getByText('Invalid operator token.')).toBeVisible();

	await page.getByLabel('Operator token').fill('operator-test-token-32chars');
	await page.getByRole('button', { name: 'Continue to operators' }).click();
	await expect(page).toHaveURL(/\/ops\/providers$/);
	await expect(page.getByRole('heading', { name: 'Providers' })).toBeVisible();
	await expect(page.getByText('psp-a').first()).toBeVisible();

	await page.getByLabel('Operation ID').fill('op-e2e-fault');
	await page.getByRole('button', { name: 'Configure fault' }).click();
	await expect(page.locator('div[role="status"]')).toContainText('Fault LOST_RESPONSE queued');

	await page.getByRole('link', { name: 'Jobs' }).click();
	await expect(page.getByRole('heading', { name: 'Jobs' })).toBeVisible();
	await expect(page.getByText('op-seed-1')).toBeVisible();
	await page.getByRole('button', { name: 'Replay' }).first().click();
	await page.getByRole('alertdialog').getByRole('button', { name: 'Queue replay' }).click();
	await expect(page.getByText('Replay queued')).toBeVisible();

	await page.getByRole('link', { name: 'Reconciliation' }).click();
	await expect(page.getByRole('heading', { name: 'Reconciliation' })).toBeVisible();
	await page.getByRole('button', { name: /Open case/ }).first().click();
	await expect(page.getByText('Evidence', { exact: true })).toBeVisible();
	await page.getByRole('button', { name: 'Recheck provider state' }).click();
	await expect(page.getByText('Investigating').first()).toBeVisible();
	await page.getByLabel('Resolution reason').fill('verified against provider evidence');
	await page.getByRole('button', { name: 'Resolve case' }).click();
	await expect(page.getByText('Resolved').first()).toBeVisible();
	await page.keyboard.press('Escape');

	await page.getByRole('link', { name: 'Audit' }).click();
	await expect(page.getByRole('heading', { name: 'Audit log' })).toBeVisible();
	await expect(page.getByText('provider.fault_configured')).toBeVisible();
	await expect(page.getByText('reconciliation.resolved')).toBeVisible();

	const storage = await page.evaluate(() => ({
		local: JSON.stringify({ ...localStorage }),
		session: JSON.stringify({ ...sessionStorage }),
		cookie: document.cookie
	}));
	expect(storage.local).not.toContain('operator-test-token-32chars');
	expect(storage.session).not.toContain('operator-test-token-32chars');
	expect(storage.cookie).not.toContain('operator-test-token-32chars');

	await page.getByRole('button', { name: 'Exit' }).click();
	await expect(page).toHaveURL(/\/ops\/login$/);
});

test('owner creates a payment intent from the dashboard with inline validation and checkout link', async ({ page }) => {
	const email = uniqueEmail('dash-create');
	await registerAndLogin(page, email);
	await onboard(page, 'Dashboard Create Shop');
	await page.goto('/payments');
	await expect(page.getByRole('heading', { name: 'Payments' })).toBeVisible();

	await page.getByRole('button', { name: 'New payment' }).click();
	const dialog = page.getByRole('dialog');
	await expect(dialog.getByText('Create payment intent')).toBeVisible();
	await dialog.getByRole('button', { name: 'Create payment' }).click();
	await expect(dialog.getByText('Order reference is required.')).toBeVisible();
	await expect(dialog.getByText('Enter a whole-rupiah amount between 1 and 1,000,000,000.')).toBeVisible();

	const orderRef = `dash-order-${Date.now()}`;
	await dialog.getByLabel('Order reference').fill(orderRef);
	await dialog.getByLabel('Amount (IDR)').fill('150000');
	await dialog.getByLabel('Capture mode').click();
	await page.getByRole('option', { name: /Manual/ }).click();
	await dialog.getByLabel(/Description/).fill('Created from dashboard');
	await dialog.getByRole('button', { name: 'Create payment' }).click();

	await expect(dialog.getByText('Payment intent created')).toBeVisible();
	await expect(dialog.getByText(orderRef)).toBeVisible();
	await expect(dialog.getByText(/150\.000/)).toBeVisible();
	await expect(dialog.getByRole('link', { name: 'Open checkout' })).toHaveAttribute('href', /\/checkout\//);
	await expect(dialog.getByRole('button', { name: /Copy checkout URL/ })).toBeVisible();
	await dialog.getByRole('link', { name: 'View payment' }).click();
	await expect(page).toHaveURL(/\/payments\//);
	await expect(page.getByRole('heading', { name: orderRef })).toBeVisible();
	await expect(page.getByText('MANUAL').first()).toBeVisible();
	await expect(page.getByText('Created from dashboard').first()).toBeVisible();
});

test('owner captures and cancels manual authorizations from payment detail', async ({ page, request }) => {
	const email = uniqueEmail('manual-actions');
	await registerAndLogin(page, email);
	await onboard(page, 'Manual Actions Shop');

	async function createManualPayment(suffix: string) {
		await page.goto('/payments');
		await page.getByRole('button', { name: 'New payment' }).click();
		const dialog = page.getByRole('dialog');
		const orderRef = `manual-${suffix}-${Date.now()}`;
		await dialog.getByLabel('Order reference').fill(orderRef);
		await dialog.getByLabel('Amount (IDR)').fill('75000');
		await dialog.getByLabel('Capture mode').click();
		await page.getByRole('option', { name: /Manual/ }).click();
		await dialog.getByRole('button', { name: 'Create payment' }).click();
		await expect(dialog.getByText('Payment intent created')).toBeVisible();
		await dialog.getByRole('link', { name: 'View payment' }).click();
		await expect(page).toHaveURL(/\/payments\/[^/]+$/);
		const id = page.url().split('/').pop()!;
		await expect(page.getByRole('heading', { name: orderRef })).toBeVisible();
		return { id, orderRef };
	}

	const capturePayment = await createManualPayment('capture');
	expect((await request.post(`${MOCK}/__test/authorize/${capturePayment.id}`)).status()).toBe(200);
	await page.getByRole('button', { name: 'Refresh' }).click();
	await expect(page.getByRole('button', { name: 'Capture authorization' })).toBeVisible();
	await page.getByRole('button', { name: 'Capture authorization' }).click();
	await expect(page.getByRole('alertdialog')).toContainText('Capture full authorization?');
	await page.getByRole('alertdialog').getByRole('button', { name: 'Capture payment' }).click();
	await expect(page.getByText('Capture requested')).toBeVisible();
	await expect(page.getByText('Succeeded').first()).toBeVisible({ timeout: 10_000 });
	await expect(page.getByRole('button', { name: 'Capture authorization' })).toHaveCount(0);

	const cancelPayment = await createManualPayment('cancel');
	expect((await request.post(`${MOCK}/__test/authorize/${cancelPayment.id}`)).status()).toBe(200);
	await page.getByRole('button', { name: 'Refresh' }).click();
	await expect(page.getByRole('button', { name: 'Cancel authorization' })).toBeVisible();
	await page.getByRole('button', { name: 'Cancel authorization' }).click();
	await expect(page.getByRole('alertdialog')).toContainText('Cancel and void authorization?');
	await page.getByRole('alertdialog').getByRole('button', { name: 'Cancel authorization' }).click();
	await expect(page.getByText('Cancellation requested')).toBeVisible();
	await expect(page.getByText('Canceled').first()).toBeVisible({ timeout: 10_000 });

	const openPayment = await createManualPayment('open-cancel');
	await page.getByRole('button', { name: 'Cancel payment' }).click();
	await expect(page.getByRole('alertdialog')).toContainText('Cancel this payment?');
	await page.getByRole('alertdialog').getByRole('button', { name: 'Cancel payment' }).click();
	await expect(page.getByText('Payment canceled')).toBeVisible();
	await expect(page.getByText('Canceled').first()).toBeVisible();
	expect(openPayment.id).toBeTruthy();
});

test('responsive and accessible shell basics at mobile width', async ({ page }) => {
	const email = uniqueEmail('mobile');
	await registerAndLogin(page, email);
	await onboard(page, 'Mobile Shop');
	await page.setViewportSize({ width: 375, height: 812 });
	await expect(page.getByRole('heading', { name: 'Dashboard' })).toBeVisible();
	const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
	expect(overflow).toBeLessThanOrEqual(1);
	await expect(page.getByRole('link', { name: 'Skip to content' })).toHaveCount(1);
	await page.getByRole('button', { name: 'Toggle Sidebar' }).click();
	await expect(page.getByRole('link', { name: 'Payments' }).first()).toBeVisible();
});


test('accessibility scan on primary public and merchant pages', async ({ page }) => {
	await page.goto('/login');
	let results = await new AxeBuilder({ page }).analyze();
	expect(summary(results)).toEqual([]);

	const email = uniqueEmail('a11y');
	await registerAndLogin(page, email);
	await onboard(page, 'A11y Shop');

	for (const path of ['/dashboard', '/payments', '/balances', '/settings/api-keys', '/settings/routing', '/settings/api-reference']) {
		await page.goto(path);
		await expect(page.locator('h1').first()).toBeVisible();
		await page.waitForLoadState('networkidle');
		results = await new AxeBuilder({ page }).analyze();
		expect(summary(results).map((item) => `${path} ${item}`)).toEqual([]);
	}

	await page.goto('/ops/login');
	results = await new AxeBuilder({ page }).analyze();
	expect(summary(results).map((item) => `ops-login ${item}`)).toEqual([]);
});


test('toast description text is readable and merchant switcher shows the merchant name before opening', async ({ page }) => {
	const email = uniqueEmail('toast');
	await registerAndLogin(page, email);
	await onboard(page, 'Readable Toast Shop');
	await expect(page.getByLabel('Active merchant')).toContainText('Readable Toast Shop');
	await expect(page.getByLabel('Active merchant')).not.toContainText('01MOCK');

	await page.goto('/login');
	await page.getByLabel('Email').fill('owner@fluxpay.test');
	await page.getByLabel('Password').fill('definitely-wrong-password');
	await page.getByRole('button', { name: 'Sign in' }).click();
	const toast = page.locator('[data-sonner-toast]').first();
	await expect(toast).toBeVisible();
	const description = toast.locator('[data-description]');
	await expect(description).toBeVisible();
	await expect(description).toContainText('UNAUTHORIZED');
	const colors = await page.evaluate(() => {
		const toast = document.querySelector('[data-sonner-toast]');
		const description = toast?.querySelector('[data-description]');
		const title = toast?.querySelector('[data-title]');
		return {
			title: title ? getComputedStyle(title).color : null,
			description: description ? getComputedStyle(description).color : null,
			opacity: description ? getComputedStyle(description).opacity : null
		};
	});
	expect(colors.opacity).toBe('1');
	expect(colors.description).toBe(colors.title);
});
