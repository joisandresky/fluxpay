#!/usr/bin/env node
/**
 * Steady provider callback inbox benchmark.
 * Requires Node 18+, psql in PATH, a running FluxPay API, and a succeeded psp-a CHARGE operation
 * (the script creates one through the public API when API_KEY is provided).
 */
import { execFileSync } from 'node:child_process';
import { createHmac } from 'node:crypto';

const BASE_URL = (process.env.BASE_URL || 'http://127.0.0.1:8088').replace(/\/$/, '');
const API_KEY = process.env.API_KEY || '';
const DATABASE_URL = process.env.DATABASE_URL || 'postgres://fluxpay:local_password@127.0.0.1:5433/fluxpay';
const PROVIDER_ID = process.env.PROVIDER_ID || 'psp-a';
const WEBHOOK_SECRET = process.env.PROVIDER_WEBHOOK_SECRET || process.env.PSP_A_WEBHOOK_SECRET || 'psp-a-webhook-secret-local-0123456789abcdef';
const RATE = Number(process.env.RATE || 50);
const DURATION_SECONDS = Number(process.env.DURATION || 20);
const SUMMARY_OUT = process.env.SUMMARY_OUT || '';
if (!/^[a-z0-9-]+$/.test(PROVIDER_ID)) throw new Error('invalid PROVIDER_ID');
if (!Number.isFinite(RATE) || RATE <= 0) throw new Error('invalid RATE');
if (!Number.isFinite(DURATION_SECONDS) || DURATION_SECONDS <= 0) throw new Error('invalid DURATION');

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const psql = (sql) =>
	execFileSync('psql', [DATABASE_URL, '-At', '-F', '\t', '-c', sql], { encoding: 'utf8' }).trim();

async function api(path, options = {}) {
	const response = await fetch(`${BASE_URL}${path}`, options);
	const text = await response.text();
	let body = null;
	try { body = text ? JSON.parse(text) : null; } catch { body = text; }
	return { status: response.status, body };
}

async function ensureSucceededCharge() {
	if (!API_KEY) throw new Error('API_KEY is required to create a fixture payment when no OPERATION env is supplied');
	const unique = `inbox-fixture-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
	const create = await api('/api/v1/payments', {
		method: 'POST',
		headers: {
			Authorization: `Bearer ${API_KEY}`,
			'Content-Type': 'application/json',
			'Idempotency-Key': unique
		},
		body: JSON.stringify({ order_ref: unique, amount: 120000, currency: 'IDR', capture_mode: 'AUTOMATIC' })
	});
	if (create.status !== 201) throw new Error(`fixture create failed: ${create.status} ${JSON.stringify(create.body)}`);
	const payment = create.body.data;
	const token = String(payment.checkout_url).split('/').pop();
	const confirm = await api(`/api/v1/checkout/${encodeURIComponent(token)}/confirm`, {
		method: 'POST',
		headers: { 'Content-Type': 'application/json' },
		body: JSON.stringify({ method: 'CARD_TEST' })
	});
	if (confirm.status !== 202) throw new Error(`fixture confirm failed: ${confirm.status} ${JSON.stringify(confirm.body)}`);
	for (let i = 0; i < 100; i++) {
		const poll = await api(`/api/v1/payments/${payment.id}`, {
			headers: { Authorization: `Bearer ${API_KEY}` }
		});
		if (poll.status === 200 && poll.body.data.status === 'SUCCEEDED') return payment;
		await sleep(100);
	}
	throw new Error('fixture payment did not reach SUCCEEDED');
}

async function fixtureOperation() {
	await ensureSucceededCharge();
	const raw = psql(`SELECT json_build_object(
		'operation_id', id,
		'type', request->>'type',
		'merchant_ref', request->>'merchant_ref',
		'amount', (request->>'amount')::bigint,
		'currency', request->>'currency',
		'method', request->>'method',
		'status', status,
		'provider_ref', provider_ref,
		'version', provider_version
	)::text
	FROM provider_operations
	WHERE provider_id = '${PROVIDER_ID}' AND request->>'type' = 'CHARGE' AND status = 'SUCCEEDED'
	ORDER BY id DESC LIMIT 1`);
	if (!raw) throw new Error('no succeeded CHARGE operation found for provider');
	return JSON.parse(raw);
}

const fixture = await fixtureOperation();
const prefix = `inbox-bench-${Date.now()}`;
const total = Math.ceil(RATE * DURATION_SECONDS);
const intervalMs = 1000 / RATE;
const started = Date.now();
let accepted = 0;
let failed = 0;
let lastError = null;
let nextAt = Date.now();

for (let i = 0; i < total; i++) {
	const wait = nextAt - Date.now();
	if (wait > 0) await sleep(wait);
	nextAt = Math.max(Date.now(), nextAt + intervalMs);
	const envelope = { ...fixture, id: `${prefix}-${i}` };
	const body = JSON.stringify(envelope);
	const timestamp = Math.floor(Date.now() / 1000);
	const signature = createHmac('sha256', WEBHOOK_SECRET).update(`${timestamp}.${body}`).digest('hex');
	try {
		const response = await api(`/api/v1/provider-webhooks/${PROVIDER_ID}`, {
			method: 'POST',
			headers: {
				'Content-Type': 'application/json',
				'x-psp-timestamp': String(timestamp),
				'x-psp-signature': `v1=${signature}`,
				'x-psp-event-id': envelope.id
			},
			body
		});
		if (response.status === 202 || response.status === 200) accepted += 1;
		else {
			failed += 1;
			lastError = `${response.status} ${JSON.stringify(response.body)}`;
		}
	} catch (error) {
		failed += 1;
		lastError = String(error);
	}
}
const elapsedMs = Date.now() - started;

// Wait for the worker to apply all events.
let stats = null;
for (let attempt = 0; attempt < 100; attempt++) {
	const raw = psql(`SELECT json_build_object(
		'total', count(*),
		'applied', count(*) FILTER (WHERE status = 'APPLIED'),
		'pending', count(*) FILTER (WHERE processed_at IS NULL),
		'quarantined', count(*) FILTER (WHERE status = 'QUARANTINED'),
		'p50_ms', round((percentile_cont(0.5) WITHIN GROUP (ORDER BY extract(epoch FROM (processed_at - received_at)) * 1000))::numeric, 2),
		'p95_ms', round((percentile_cont(0.95) WITHIN GROUP (ORDER BY extract(epoch FROM (processed_at - received_at)) * 1000))::numeric, 2),
		'p99_ms', round((percentile_cont(0.99) WITHIN GROUP (ORDER BY extract(epoch FROM (processed_at - received_at)) * 1000))::numeric, 2),
		'max_ms', round((max(extract(epoch FROM (processed_at - received_at)) * 1000))::numeric, 2)
	)::text FROM inbox_events WHERE event_id LIKE '${prefix}%'`);
	stats = JSON.parse(raw);
	if (Number(stats.pending) === 0) break;
	await sleep(100);
}

const summary = {
	prefix,
	provider_id: PROVIDER_ID,
	target_rate_per_s: RATE,
	duration_s: DURATION_SECONDS,
	accepted,
	failed,
	actual_rate_per_s: Number((accepted / (elapsedMs / 1000)).toFixed(2)),
	last_error: lastError,
	inbox: stats
};
const line = JSON.stringify(summary, null, 2);
console.log(line);
if (SUMMARY_OUT) {
	const { writeFileSync } = await import('node:fs');
	writeFileSync(SUMMARY_OUT, `${line}\n`);
}
if (failed > 0 || Number(stats.pending) > 0) process.exitCode = 1;
