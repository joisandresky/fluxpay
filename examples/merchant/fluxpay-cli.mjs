#!/usr/bin/env node
/**
 * Minimal FluxPay sandbox CLI (Node 18+ fetch, no dependencies).
 * Env: API_BASE (default http://127.0.0.1:8080), API_KEY (required).
 */
import { randomUUID } from 'node:crypto';

const API_BASE = (process.env.API_BASE || 'http://127.0.0.1:8080').replace(/\/$/, '');
const API_KEY = process.env.API_KEY || '';

function usage() {
	console.log(`FluxPay sandbox CLI
Usage:
  fluxpay-cli create --amount 150000 [--order-ref ref] [--capture AUTOMATIC|MANUAL] [--description text]
  fluxpay-cli status <payment_id>
  fluxpay-cli confirm <checkout_url_or_token> [--method CARD_TEST|VA_TEST|QR_TEST]
  fluxpay-cli refund <payment_id> --amount 50000 [--reason text]
  fluxpay-cli capture <payment_id>
  fluxpay-cli cancel <payment_id>
  fluxpay-cli payout --amount 98000
Env: API_BASE (default ${API_BASE}), API_KEY (required)`);
}

function arg(args, name, fallback = undefined) {
	const index = args.indexOf(`--${name}`);
	if (index === -1) return fallback;
	return args[index + 1] ?? fallback;
}

function fail(message) {
	console.error(`error: ${message}`);
	process.exit(1);
}

async function call(method, path, body, idempotencyKey) {
	if (!API_KEY) fail('API_KEY is required');
	const headers = { Accept: 'application/json', Authorization: `Bearer ${API_KEY}` };
	if (body !== undefined) headers['Content-Type'] = 'application/json';
	if (idempotencyKey) headers['Idempotency-Key'] = idempotencyKey;
	const response = await fetch(`${API_BASE}${path}`, {
		method,
		headers,
		body: body === undefined ? undefined : JSON.stringify(body)
	});
	const text = await response.text();
	let payload;
	try { payload = text ? JSON.parse(text) : null; } catch { payload = text; }
	if (!response.ok) {
		const error = payload?.error;
		fail(`${response.status} ${error?.code ?? 'REQUEST_FAILED'}: ${error?.message ?? 'request failed'}${error?.request_id ? ` (request ${error.request_id})` : ''}`);
	}
	return payload;
}

const [command, ...args] = process.argv.slice(2);
if (!command || command === '--help' || command === '-h') {
	usage();
	process.exit(0);
}

try {
	let result;
	if (command === 'create') {
		const amount = Number(arg(args, 'amount', '150000'));
		const orderRef = arg(args, 'order-ref', `cli-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`);
		const capture = arg(args, 'capture', 'AUTOMATIC');
		const description = arg(args, 'description');
		const body = { order_ref: orderRef, amount, currency: 'IDR', capture_mode: capture };
		if (description) body.description = description;
		result = await call('POST', '/api/v1/payments', body, arg(args, 'idempotency-key', `cli-${randomUUID()}`));
	} else if (command === 'status') {
		const id = args[0];
		if (!id) fail('payment_id is required');
		result = await call('GET', `/api/v1/payments/${encodeURIComponent(id)}`);
	} else if (command === 'confirm') {
		const source = args[0];
		if (!source) fail('checkout_url_or_token is required');
		const token = source.replace(/\/+$/, '').split('/').pop();
		const method = arg(args, 'method', 'CARD_TEST');
		result = await call('POST', `/api/v1/checkout/${encodeURIComponent(token)}/confirm`, { method });
	} else if (command === 'refund') {
		const id = args[0];
		const amount = Number(arg(args, 'amount'));
		if (!id || !Number.isInteger(amount) || amount < 1) fail('payment_id and --amount are required');
		const body = { amount };
		const reason = arg(args, 'reason');
		if (reason) body.reason = reason;
		result = await call('POST', `/api/v1/payments/${encodeURIComponent(id)}/refunds`, body, arg(args, 'idempotency-key', `cli-refund-${randomUUID()}`));
	} else if (command === 'capture' || command === 'cancel') {
		const id = args[0];
		if (!id) fail('payment_id is required');
		result = await call('POST', `/api/v1/payments/${encodeURIComponent(id)}/${command}`);
	} else if (command === 'payout') {
		const amount = Number(arg(args, 'amount'));
		if (!Number.isInteger(amount) || amount < 1) fail('--amount is required');
		result = await call('POST', '/api/v1/payouts', { amount }, arg(args, 'idempotency-key', `cli-payout-${randomUUID()}`));
	} else {
		usage();
		process.exit(1);
	}
	console.log(JSON.stringify(result, null, 2));
} catch (error) {
	fail(error instanceof Error ? error.message : String(error));
}
