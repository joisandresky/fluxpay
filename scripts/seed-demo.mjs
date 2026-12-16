import fs from 'node:fs';
import path from 'node:path';

const API = process.env.API_BASE || 'http://127.0.0.1:8080';
const WEB_ORIGIN = 'http://localhost:5173';
const OUT_DIR = process.env.OUT_DIR || '/tmp/fluxpay-local';
const OWNER_EMAIL = 'owner@fluxpay.test';
const VIEWER_EMAIL = 'viewer@fluxpay.test';
const PASSWORD = 'fluxpay-demo-password';
const ALL_SCOPES = [
	'payments:read',
	'payments:write',
	'refunds:read',
	'refunds:write',
	'balances:read',
	'payouts:read',
	'payouts:write',
	'webhooks:manage'
];
const ALL_EVENTS = [
	'payment.created',
	'payment.processing',
	'payment.authorized',
	'payment.succeeded',
	'payment.attempt_declined',
	'payment.canceled',
	'payment.expired',
	'refund.requested',
	'refund.succeeded',
	'refund.failed',
	'settlement.succeeded',
	'payout.requested',
	'payout.succeeded',
	'payout.failed'
];

fs.mkdirSync(OUT_DIR, { recursive: true });
let ownerCookie = '';

async function api(urlPath, options = {}) {
	const { method = 'GET', body, cookie, headers = {} } = options;
	const requestHeaders = { Accept: 'application/json', ...headers };
	if (body !== undefined) requestHeaders['Content-Type'] = 'application/json';
	const activeCookie = cookie === undefined ? ownerCookie : cookie;
	if (activeCookie) requestHeaders.Cookie = activeCookie;
	const response = await fetch(`${API}${urlPath}`, {
		method,
		headers: requestHeaders,
		body: body !== undefined ? JSON.stringify(body) : undefined
	});
	const text = await response.text();
	let parsed = null;
	if (text) {
		try { parsed = JSON.parse(text); } catch { parsed = null; }
	}
	const setCookies = typeof response.headers.getSetCookie === 'function' ? response.headers.getSetCookie() : [];
	const session = setCookies.map((c) => c.split(';')[0]).find((c) => c.startsWith('fluxpay_session='));
	return { status: response.status, body: parsed, session };
}

async function waitForApi() {
	for (let attempt = 0; attempt < 60; attempt += 1) {
		try {
			const response = await fetch(`${API}/health`);
			if (response.ok) return;
		} catch {}
		await new Promise((resolve) => setTimeout(resolve, 500));
	}
	throw new Error(`API did not become healthy at ${API}`);
}

async function register(email) {
	const result = await api('/api/v1/auth/register', {
		method: 'POST',
		body: { email, password: PASSWORD },
		headers: { Origin: WEB_ORIGIN },
		cookie: ''
	});
	if (![201, 409].includes(result.status)) {
		throw new Error(`register ${email} failed: ${result.status} ${JSON.stringify(result.body)}`);
	}
}

async function login(email) {
	const result = await api('/api/v1/auth/login', {
		method: 'POST',
		body: { email, password: PASSWORD },
		headers: { Origin: WEB_ORIGIN },
		cookie: ''
	});
	if (result.status !== 200 || !result.session) {
		throw new Error(`login ${email} failed: ${result.status} ${JSON.stringify(result.body)}`);
	}
	ownerCookie = result.session;
	return result;
}

await waitForApi();
await register(OWNER_EMAIL);
const ownerLogin = await login(OWNER_EMAIL);
const me = (await api('/api/v1/me')).body?.data;
if (!me) throw new Error('Could not load /me after owner login');
let merchant = me.memberships?.[0];
if (!merchant) {
	const createdMerchant = await api('/api/v1/merchants', {
		method: 'POST',
		body: { name: 'Demo Shop', email: 'demo-shop@fluxpay.test', address: 'Jakarta Sandbox', website: 'https://demo-shop.example.test' },
		headers: { Origin: WEB_ORIGIN }
	});
	if (createdMerchant.status !== 201) {
		throw new Error(`create merchant failed: ${createdMerchant.status} ${JSON.stringify(createdMerchant.body)}`);
	}
	merchant = { merchant_id: createdMerchant.body.data.id, merchant_name: createdMerchant.body.data.name, role: 'owner' };
}
const merchantId = merchant.merchant_id;

await register(VIEWER_EMAIL);
const addViewer = await api(`/api/v1/merchants/${merchantId}/members`, {
	method: 'POST',
	body: { email: VIEWER_EMAIL },
	headers: { Origin: WEB_ORIGIN }
});
if (![201, 409].includes(addViewer.status)) {
	console.warn(`viewer add warning: ${addViewer.status} ${JSON.stringify(addViewer.body)}`);
}

const keyResult = await api(`/api/v1/api-keys?merchant_id=${merchantId}`, {
	method: 'POST',
	body: { scopes: ALL_SCOPES },
	headers: { Origin: WEB_ORIGIN }
});
if (keyResult.status !== 201) {
	throw new Error(`create API key failed: ${keyResult.status} ${JSON.stringify(keyResult.body)}`);
}
const apiToken = keyResult.body.data.token;

// Keep the local demo webhook endpoint deterministic: disable old endpoints, then create a fresh one.
const existingEndpoints = await api(`/api/v1/webhook-endpoints?merchant_id=${merchantId}`);
for (const endpoint of existingEndpoints.body?.data ?? []) {
	await api(`/api/v1/webhook-endpoints/${endpoint.id}?merchant_id=${merchantId}`, {
		method: 'DELETE',
		headers: { Origin: WEB_ORIGIN }
	});
}
const endpointResult = await api(`/api/v1/webhook-endpoints?merchant_id=${merchantId}`, {
	method: 'POST',
	body: { url: process.env.WEBHOOK_RECEIVER_URL || 'http://127.0.0.1:9090/webhook', event_types: ALL_EVENTS },
	headers: { Origin: WEB_ORIGIN }
});
if (endpointResult.status !== 201) {
	throw new Error(`create webhook endpoint failed: ${endpointResult.status} ${JSON.stringify(endpointResult.body)}`);
}
const webhookSecret = endpointResult.body.data.secret;

const orderRef = `demo-order-${Date.now()}`;
const paymentResult = await api('/api/v1/payments', {
	method: 'POST',
	body: { order_ref: orderRef, amount: 150000, currency: 'IDR', capture_mode: 'AUTOMATIC', description: 'Demo payment for local testing' },
	headers: { Origin: WEB_ORIGIN, Authorization: `Bearer ${apiToken}`, 'Idempotency-Key': `seed-${orderRef}` },
	cookie: ''
});
let payment = null;
if (paymentResult.status === 201) {
	payment = paymentResult.body.data;
} else if (paymentResult.status === 401 || paymentResult.status === 403) {
	throw new Error(`demo payment failed: ${paymentResult.status} ${JSON.stringify(paymentResult.body)}`);
} else {
	console.warn(`demo payment warning: ${paymentResult.status} ${JSON.stringify(paymentResult.body)}`);
}

const operatorToken = process.env.OPERATOR_TOKEN || 'fluxpay-local-operator-token-0123456789abcdef';
const credentials = {
	OWNER_EMAIL,
	VIEWER_EMAIL,
	PASSWORD,
	MERCHANT_ID: merchantId,
	MERCHANT_NAME: merchant.merchant_name,
	API_KEY: apiToken,
	WEBHOOK_URL: process.env.WEBHOOK_RECEIVER_URL || 'http://127.0.0.1:9090/webhook',
	WEBHOOK_SECRET: webhookSecret,
	OPERATOR_TOKEN: operatorToken,
	DEMO_PAYMENT_ID: payment?.id || '',
	DEMO_CHECKOUT_URL: payment?.checkout_url || '',
	WEB_APP_URL: 'http://localhost:5173/login',
	OPERATOR_CONSOLE_URL: 'http://localhost:5173/ops/login'
};
const shellQuote = (value) => `'${String(value).replaceAll("'", "'\\''")}'`;
fs.writeFileSync(
	path.join(OUT_DIR, 'credentials.env'),
	Object.entries(credentials).map(([k, v]) => `${k}=${shellQuote(v)}`).join('\n') + '\n'
);
fs.writeFileSync(path.join(OUT_DIR, 'webhook_secret.txt'), webhookSecret + '\n');

console.log('Seeded FluxPay local sandbox credentials.');
console.log(`Merchant: ${merchantId} (${merchant.merchant_name})`);
console.log(`Owner: ${OWNER_EMAIL} / ${PASSWORD}`);
console.log(`Viewer: ${VIEWER_EMAIL} / ${PASSWORD}`);
console.log(`API key: ${apiToken}`);
console.log(`Webhook secret: ${webhookSecret}`);
console.log(`Demo checkout: ${credentials.DEMO_CHECKOUT_URL}`);
