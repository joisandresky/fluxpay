#!/usr/bin/env node
// Sample merchant client: create payment -> hosted checkout confirm -> refund -> settlement -> payout.
// Requires a running FluxPay API, worker and mock PSP. Uses only Node 18+ built-in fetch.
const API = (process.env.API_BASE || 'http://127.0.0.1:8080').replace(/\/+$/, '');
const API_KEY = process.env.API_KEY || '';
if (!API_KEY) {
	console.error('Set API_KEY to a merchant key with payments/refunds/balances/payouts scopes.');
	process.exit(1);
}

async function call(method, path, { body, auth = true, idempotencyKey } = {}) {
	const headers = { Accept: 'application/json' };
	if (auth) headers.Authorization = `Bearer ${API_KEY}`;
	if (body !== undefined) headers['Content-Type'] = 'application/json';
	if (idempotencyKey) headers['Idempotency-Key'] = idempotencyKey;
	const response = await fetch(`${API}${path}`, {
		method,
		headers,
		body: body !== undefined ? JSON.stringify(body) : undefined
	});
	const text = await response.text();
	const payload = text ? JSON.parse(text) : null;
	if (!response.ok) {
		throw new Error(`${method} ${path} failed: ${response.status} ${JSON.stringify(payload)}`);
	}
	return payload?.data ?? payload;
}

async function waitFor(label, fn, timeoutMs = 20_000, intervalMs = 500) {
	const deadline = Date.now() + timeoutMs;
	let last = null;
	while (Date.now() < deadline) {
		last = await fn();
		if (last?.done) return last.value;
		await new Promise((resolve) => setTimeout(resolve, intervalMs));
	}
	throw new Error(`Timed out waiting for ${label}; last state: ${JSON.stringify(last?.value)}`);
}

const orderRef = `sample-shop-${Date.now()}`;
console.log(`[shop] creating payment ${orderRef}...`);
const payment = await call('POST', '/api/v1/payments', {
	body: {
		order_ref: orderRef,
		amount: 150_000,
		currency: 'IDR',
		capture_mode: 'AUTOMATIC',
		description: 'Sample merchant demo payment'
	},
	idempotencyKey: `sample-${orderRef}`
});
console.log(`[shop] payment ${payment.id} created; checkout ${payment.checkout_url}`);

const token = new URL(payment.checkout_url).pathname.split('/').filter(Boolean).pop();
console.log('[shop] confirming hosted checkout with CARD_TEST...');
await call('POST', `/api/v1/checkout/${token}/confirm`, { body: { method: 'CARD_TEST' }, auth: false });

const captured = await waitFor('payment SUCCEEDED', async () => {
	const detail = await call('GET', `/api/v1/payments/${payment.id}`);
	return { done: detail.status === 'SUCCEEDED', value: detail };
});
console.log(`[shop] payment ${captured.id} status=${captured.status} refundable=${captured.refundable_amount}`);

const refundAmount = Math.min(50_000, captured.refundable_amount);
let refund = null;
if (refundAmount > 0) {
	console.log(`[shop] requesting refund ${refundAmount}...`);
	refund = await call('POST', `/api/v1/payments/${captured.id}/refunds`, {
		body: { amount: refundAmount, reason: 'requested_by_customer' },
		idempotencyKey: `sample-refund-${orderRef}`
	});
	refund = await waitFor('refund SUCCEEDED', async () => {
		const detail = await call('GET', `/api/v1/refunds/${refund.id}`);
		return { done: detail.status === 'SUCCEEDED', value: detail };
	});
	console.log(`[shop] refund ${refund.id} status=${refund.status} amount=${refund.amount}`);
}

console.log('[shop] waiting for automatic settlement from provider report...');
const settlement = await waitFor('settlement SUCCEEDED', async () => {
	const list = await call('GET', '/api/v1/settlements');
	const items = Array.isArray(list) ? list : (list?.data ?? []);
	const found = items.find((item) => item.status === 'SUCCEEDED');
	return { done: Boolean(found), value: found ?? items[0] };
});
console.log(`[shop] settlement ${settlement.id} status=${settlement.status} net=${settlement.net_amount}`);

const balances = await call('GET', '/api/v1/balances');
const available = balances.available;
if (available > 0) {
	console.log(`[shop] requesting payout ${available}...`);
	let payout = await call('POST', '/api/v1/payouts', {
		body: { amount: available },
		idempotencyKey: `sample-payout-${orderRef}`
	});
	payout = await waitFor('payout SUCCEEDED', async () => {
		const detail = await call('GET', `/api/v1/payouts/${payout.id}`);
		return { done: detail.status === 'SUCCEEDED', value: detail };
	});
	console.log(`[shop] payout ${payout.id} status=${payout.status} amount=${payout.amount}`);
} else {
	console.log('[shop] no available balance for payout');
}

const finalBalances = await call('GET', '/api/v1/balances');
console.log('[shop] final balances:', JSON.stringify(finalBalances));
console.log('[shop] sample journey completed successfully.');
