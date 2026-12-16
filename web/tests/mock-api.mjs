import http from 'node:http';
import { randomUUID } from 'node:crypto';

const PORT = Number(process.env.MOCK_PORT || 18080);
const OPERATOR_TOKEN = process.env.MOCK_OPERATOR_TOKEN || 'operator-test-token-32chars';
const ALLOWED_ORIGINS = new Set(['http://localhost:4173', 'http://127.0.0.1:4173', 'http://localhost:5173', 'http://127.0.0.1:5173']);
let seq = 0;
const nextId = (prefix = '01MOCK') => `${prefix}${String(++seq).padStart(20, '0')}`;
const now = () => new Date().toISOString();

const users = [];
const sessions = new Map();
const merchants = [];
const memberships = [];
const apiKeys = [];
const payments = new Map();
const refunds = new Map();
const payouts = new Map();
const settlements = [];
const balances = new Map();
const ledger = [];
const webhookEndpoints = new Map();
const deliveries = [];
const idempotency = new Map();
const orderIndex = new Map();
const opsAudit = [];
const opsCases = [
	{
		id: 'case-seed-1',
		case_key: 'report_mismatch:psp-a:op-seed-1',
		case_type: 'PROVIDER_REPORT_MISMATCH',
		severity: 'HIGH',
		provider_id: 'psp-a',
		merchant_id: null,
		entity_type: 'provider_operation',
		entity_id: 'op-seed-1',
		status: 'OPEN',
		evidence: {
			local: { status: 'SUCCEEDED', amount: 150000, currency: 'IDR', type: 'CHARGE' },
			provider: { operation_id: 'op-seed-1', status: 'SUCCEEDED', amount: 150000, currency: 'IDR' }
		},
		resolution_reason: null,
		resolved_by: null,
		created_at: now(),
		updated_at: now(),
		last_checked_at: now(),
		resolved_at: null
	}
];
const opsProviders = [
	{ id: 'psp-a', base_url: 'http://127.0.0.1:8081', enabled: true, priority: 10, capabilities: [{ method: 'CARD_TEST', capture_mode: 'AUTOMATIC' }, { method: 'VA_TEST', capture_mode: 'AUTOMATIC' }, { method: 'QR_TEST', capture_mode: 'AUTOMATIC' }] },
	{ id: 'psp-b', base_url: 'http://127.0.0.1:8082', enabled: true, priority: 20, capabilities: [{ method: 'CARD_TEST', capture_mode: 'AUTOMATIC' }, { method: 'VA_TEST', capture_mode: 'AUTOMATIC' }, { method: 'QR_TEST', capture_mode: 'AUTOMATIC' }] }
];
let routing = { version: 1, source: 'environment', selection: 'lowest_priority_then_provider_id', providers: opsProviders.map((p) => ({ id: p.id, enabled: p.enabled, priority: p.priority, overridden: false, capabilities: p.capabilities })) };
const providerJobs = [
	{ operation_id: 'op-seed-1', provider_id: 'psp-a', operation_type: 'CHARGE', operation_status: 'UNKNOWN', state: 'RETRY_WAIT', attempts: 1, available_at: now(), lease_until: null }
];
const durableJobs = [
	{ id: 'job-seed-1', kind: 'WEBHOOK_DELIVERY', logical_id: 'delivery-seed-1', state: 'RETRY_WAIT', attempts: 2, available_at: now(), lease_until: null, last_error: 'receiver returned HTTP 500' }
];

function send(res, status, body, headers = {}) {
	const payload = body === undefined ? '' : JSON.stringify(body);
	res.writeHead(status, { 'content-type': 'application/json', 'x-request-id': nextId('req'), ...headers });
	res.end(payload);
}
function ok(res, data, status = 200) { send(res, status, { success: true, data }); }
function csv(res, filename, body) {
	res.writeHead(200, { 'content-type': 'text/csv; charset=utf-8', 'cache-control': 'no-store', 'content-disposition': `attachment; filename="${filename}"` });
	res.end(body);
}
function fail(res, status, code, message) { send(res, status, { success: false, error: { code, message, request_id: nextId('req') } }); }
function error(status, code, message) { const e = new Error(message); e.status = status; e.code = code; throw e; }

function parseCookies(req) {
	const out = {};
	for (const part of (req.headers.cookie || '').split(';')) {
		const index = part.indexOf('=');
		if (index === -1) continue;
		out[part.slice(0, index).trim()] = decodeURIComponent(part.slice(index + 1).trim());
	}
	return out;
}
function sessionUser(req) {
	const token = parseCookies(req).fluxpay_session;
	if (!token) return null;
	const userId = sessions.get(token);
	return users.find((u) => u.id === userId) || null;
}
function membershipFor(userId, merchantId) {
	return memberships.find((m) => m.user_id === userId && m.merchant_id === merchantId);
}
function bearerKey(req) {
	const header = req.headers.authorization || '';
	if (!/^Bearer /i.test(header)) return null;
	const token = header.slice(7).trim();
	return apiKeys.find((key) => key.token === token && !key.revoked_at) || null;
}
function trustedOrigin(req) {
	return ALLOWED_ORIGINS.has(req.headers.origin || '');
}
function merchantAuth(req, url, write = false) {
	const key = bearerKey(req);
	if (key) {
		if (write && !key.scopes.some((s) => s.endsWith(':write') || s === 'webhooks:manage')) {
			error(403, 'FORBIDDEN', 'Insufficient API key scope');
		}
		return { merchant_id: key.merchant_id, role: 'owner', via: 'key', key };
	}
	const user = sessionUser(req);
	if (!user) error(401, 'UNAUTHORIZED', 'Authentication required');
	const merchantId = url.searchParams.get('merchant_id');
	if (!merchantId) error(400, 'VALIDATION_ERROR', 'A merchant_id query parameter is required');
	const membership = membershipFor(user.id, merchantId);
	if (!membership) error(404, 'NOT_FOUND', 'Data not found');
	if (write) {
		if (membership.role !== 'owner') error(403, 'OWNER_MEMBERSHIP_REQUIRED', 'Owner membership required');
		if (!trustedOrigin(req)) error(403, 'CSRF_ORIGIN_DENIED', 'CSRF origin denied');
	}
	return { merchant_id: merchantId, role: membership.role, via: 'session', user };
}
function requireOps(req) {
	if ((req.headers.authorization || '') !== `Bearer ${OPERATOR_TOKEN}`) error(401, 'UNAUTHORIZED', 'Operator token required');
}
function balancesFor(merchantId) {
	if (!balances.has(merchantId)) balances.set(merchantId, { pending: 0, available: 0, refund_reserved: 0, payout_reserved: 0 });
	return balances.get(merchantId);
}
function paymentView(payment) {
	return {
		id: payment.id,
		order_ref: payment.order_ref,
		amount: payment.amount,
		currency: payment.currency,
		capture_mode: payment.capture_mode,
		description: payment.description ?? null,
		status: payment.status,
		version: payment.version,
		created_at: payment.created_at,
		expires_at: payment.expires_at
	};
}
function paymentDetail(payment) {
	return {
		...paymentView(payment),
		attempts: payment.attempts,
		refund_totals: payment.refund_totals,
		refundable_amount: payment.refundable_amount,
		settlement_summary: payment.settlement_summary
	};
}
function addLedger(merchantId, sourceType, sourceId, postingKind, accountType, direction, amount) {
	ledger.push({ id: nextId(), journal_id: nextId('jrn'), source_type: sourceType, source_id: sourceId, posting_kind: postingKind, account_type: accountType, direction, amount, currency: 'IDR', created_at: now(), merchant_id: merchantId });
}
function readBody(req) {
	return new Promise((resolve, reject) => {
		let raw = '';
		req.on('data', (chunk) => { raw += chunk; });
		req.on('end', () => {
			if (!raw) return resolve(null);
			try { resolve(JSON.parse(raw)); } catch { resolve(null); }
		});
		req.on('error', reject);
	});
}

const server = http.createServer(async (req, res) => {
	const url = new URL(req.url || '/', 'http://localhost');
	const path = url.pathname;
	const method = req.method || 'GET';
	try {
		// Test-only helpers
		if (method === 'POST' && path.startsWith('/__test/authorize/')) {
			const payment = payments.get(path.split('/').pop());
			if (!payment) error(404, 'NOT_FOUND', 'Payment not found');
			payment.status = 'AUTHORIZED';
			payment.version += 1;
			payment.attempts.push({ id: nextId(), status: 'AUTHORIZED', created_at: now(), updated_at: now() });
			return ok(res, paymentDetail(payment));
		}
		if (method === 'POST' && path.startsWith('/__test/capture/')) {
			const payment = payments.get(path.split('/').pop());
			if (!payment) error(404, 'NOT_FOUND', 'Payment not found');
			if (payment.status !== 'SUCCEEDED') {
				payment.status = 'SUCCEEDED';
				payment.version += 1;
				const attempt = { id: nextId(), status: 'CAPTURED', created_at: now(), updated_at: now() };
				payment.attempts.push(attempt);
				payment.refundable_amount = payment.amount;
				payment.settlement_summary = { settlement_state: 'PENDING', gross_amount: payment.amount, refunded_before_settlement: 0, settled_amount: 0, fee_amount: 0, net_amount: 0 };
				balancesFor(payment.merchant_id).pending += payment.amount;
				addLedger(payment.merchant_id, 'PAYMENT_ATTEMPT', attempt.id, 'CAPTURE', 'MERCHANT_PENDING', 'CREDIT', payment.amount);
			}
			return ok(res, paymentDetail(payment));
		}
		if (method === 'POST' && path.startsWith('/__test/settle/')) {
			const merchantId = path.split('/').pop();
			const balance = balancesFor(merchantId);
			const amount = balance.pending;
			balance.pending = 0;
			balance.available += amount;
			const settlement = {
				id: nextId('stl'),
				merchant_id: merchantId,
				provider_id: 'psp-a',
				currency: 'IDR',
				eligible_amount: amount,
				fee_bps: 0,
				fee_amount: 0,
				net_amount: amount,
				status: 'SUCCEEDED',
				created_at: now(),
				updated_at: now(),
				items: [{ capture_id: 'allocation-1', gross_amount: amount, refunded_before_settlement: 0, eligible_amount: amount, fee_amount: 0, net_amount: amount }]
			};
			settlements.unshift(settlement);
			addLedger(merchantId, 'SETTLEMENT', settlement.id, 'ALLOCATE', 'MERCHANT_AVAILABLE', 'CREDIT', amount);
			return ok(res, settlement);
		}
		if (method === 'POST' && path === '/__test/reset') {
			payments.clear(); refunds.clear(); payouts.clear(); settlements.length = 0; ledger.length = 0; balances.clear(); webhookEndpoints.clear(); deliveries.length = 0;
			return send(res, 200, { ok: true });
		}

		if (method === 'POST' && path === '/api/v1/auth/register') {
			const body = await readBody(req);
			const email = String(body?.email || '').trim().toLowerCase();
			const password = String(body?.password || '');
			if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email) || password.length < 8) error(400, 'VALIDATION_ERROR', 'Invalid email or password must be at least 8 characters');
			if (users.some((u) => u.email === email)) error(409, 'EMAIL_ALREADY_REGISTERED', 'Email already registered please use another one');
			const user = { id: nextId(), email, password, created_at: now() };
			users.push(user);
			return ok(res, { id: user.id, email: user.email, created_at: user.created_at }, 201);
		}
		if (method === 'POST' && path === '/api/v1/auth/login') {
			const body = await readBody(req);
			const email = String(body?.email || '').trim().toLowerCase();
			const user = users.find((u) => u.email === email && u.password === body?.password);
			if (!user) error(401, 'UNAUTHORIZED', 'Invalid credentials');
			const token = randomUUID();
			sessions.set(token, user.id);
			res.setHeader('set-cookie', `fluxpay_session=${token}; Path=/api/v1; HttpOnly; SameSite=Lax; Max-Age=86400`);
			return ok(res, { id: user.id, email: user.email, created_at: user.created_at });
		}
		if (method === 'POST' && path === '/api/v1/auth/logout') {
			const token = parseCookies(req).fluxpay_session;
			if (token) sessions.delete(token);
			res.setHeader('set-cookie', 'fluxpay_session=; Path=/api/v1; HttpOnly; SameSite=Lax; Max-Age=0');
			return send(res, 204, undefined);
		}
		if (method === 'GET' && path === '/api/v1/me') {
			const user = sessionUser(req);
			if (!user) error(401, 'UNAUTHORIZED', 'Authentication required');
			const members = memberships.filter((m) => m.user_id === user.id).map((m) => {
				const merchant = merchants.find((mm) => mm.id === m.merchant_id);
				return { merchant_id: m.merchant_id, merchant_name: merchant?.name || 'Merchant', role: m.role };
			});
			return ok(res, { id: user.id, email: user.email, created_at: user.created_at, memberships: members });
		}
		if (method === 'POST' && path === '/api/v1/merchants') {
			const user = sessionUser(req);
			if (!user) error(401, 'UNAUTHORIZED', 'Authentication required');
			if (!trustedOrigin(req)) error(403, 'CSRF_ORIGIN_DENIED', 'CSRF origin denied');
			const body = await readBody(req);
			if (!String(body?.name || '').trim() || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(String(body?.email || ''))) error(400, 'VALIDATION_ERROR', 'Invalid merchant input');
			if (merchants.some((m) => m.email === body.email)) error(409, 'MERCHANT_EMAIL_ALREADY_EXISTS', 'Merchant email already exists');
			const merchant = { id: nextId(), name: String(body.name).trim(), email: String(body.email).trim(), created_at: now() };
			merchants.push(merchant);
			memberships.push({ merchant_id: merchant.id, user_id: user.id, role: 'owner' });
			return ok(res, merchant, 201);
		}
		let match;
		if ((match = path.match(/^\/api\/v1\/merchants\/([^/]+)\/members$/))) {
			const user = sessionUser(req);
			if (!user) error(401, 'UNAUTHORIZED', 'Authentication required');
			const merchantId = match[1];
			const membership = membershipFor(user.id, merchantId);
			if (!membership) error(404, 'NOT_FOUND', 'Data not found');
			if (membership.role !== 'owner') error(403, 'OWNER_MEMBERSHIP_REQUIRED', 'Owner membership required');
			if (method === 'GET') return ok(res, memberships.filter((m) => m.merchant_id === merchantId).map((m) => ({ user_id: m.user_id, email: users.find((u) => u.id === m.user_id)?.email || '', role: m.role })));
			if (!trustedOrigin(req)) error(403, 'CSRF_ORIGIN_DENIED', 'CSRF origin denied');
			if (method === 'POST') {
				const body = await readBody(req);
				const target = users.find((u) => u.email === String(body?.email || '').trim().toLowerCase());
				if (!target) error(404, 'NOT_FOUND', 'User not found');
				if (membershipFor(target.id, merchantId)) error(409, 'MEMBER_ALREADY_EXISTS', 'User is already a merchant member');
				memberships.push({ merchant_id: merchantId, user_id: target.id, role: 'viewer' });
				return ok(res, { user_id: target.id, email: target.email, role: 'viewer' }, 201);
			}
		}
		if ((match = path.match(/^\/api\/v1\/merchants\/([^/]+)\/members\/([^/]+)$/)) && method === 'DELETE') {
			const user = sessionUser(req);
			if (!user) error(401, 'UNAUTHORIZED', 'Authentication required');
			if (!trustedOrigin(req)) error(403, 'CSRF_ORIGIN_DENIED', 'CSRF origin denied');
			const membership = membershipFor(user.id, match[1]);
			if (!membership) error(404, 'NOT_FOUND', 'Data not found');
			if (membership.role !== 'owner') error(403, 'OWNER_MEMBERSHIP_REQUIRED', 'Owner membership required');
			const index = memberships.findIndex((m) => m.merchant_id === match[1] && m.user_id === match[2] && m.role === 'viewer');
			if (index === -1) error(404, 'NOT_FOUND', 'Data not found');
			memberships.splice(index, 1);
			return send(res, 204, undefined);
		}

		if ((match = path.match(/^\/api\/v1\/api-keys(?:\/([^/]+))?$/))) {
			const user = sessionUser(req);
			if (!user) error(401, 'UNAUTHORIZED', 'Authentication required');
			const merchantId = url.searchParams.get('merchant_id');
			if (!merchantId) error(400, 'VALIDATION_ERROR', 'A merchant_id query parameter is required');
			const membership = membershipFor(user.id, merchantId);
			if (!membership) error(404, 'NOT_FOUND', 'Data not found');
			if (membership.role !== 'owner') error(403, 'OWNER_MEMBERSHIP_REQUIRED', 'Owner membership required');
			if (method === 'GET') return ok(res, apiKeys.filter((k) => k.merchant_id === merchantId).map(({ token: _token, ...key }) => key));
			if (!trustedOrigin(req)) error(403, 'CSRF_ORIGIN_DENIED', 'CSRF origin denied');
			if (method === 'POST') {
				const body = await readBody(req);
				const scopes = Array.isArray(body?.scopes) ? body.scopes : [];
				if (scopes.length === 0) error(400, 'VALIDATION_ERROR', 'Provide scopes');
				const id = nextId();
				const prefix = `fp_test_${id}`;
				const token = `${prefix}.${randomUUID().replaceAll('-', '')}`;
				const key = { id, merchant_id: merchantId, prefix, scopes, created_at: now(), revoked_at: null, token };
				apiKeys.push(key);
				const { token: revealed, ...meta } = key;
				return ok(res, { ...meta, token: revealed }, 201);
			}
			if (method === 'DELETE' && match[1]) {
				const key = apiKeys.find((k) => k.id === match[1] && k.merchant_id === merchantId);
				if (!key) error(404, 'NOT_FOUND', 'Data not found');
				key.revoked_at = now();
				return send(res, 204, undefined);
			}
		}

		if (method === 'GET' && path === '/api/v1/payments/export') {
			const auth = merchantAuth(req, url, false);
			const rows = [...payments.values()].filter((p) => p.merchant_id === auth.merchant_id);
			const escape = (value) => `"${String(value ?? '').replaceAll('"', '""')}"`;
			const body = ['id,order_ref,amount,currency,status,created_at', ...rows.map((p) => [p.id, p.order_ref, p.amount, p.currency, p.status, p.created_at].map(escape).join(','))].join('\n') + '\n';
			return csv(res, 'payments.csv', body);
		}
		if (method === 'POST' && path === '/api/v1/payments') {
			const auth = merchantAuth(req, url, true);
			if (auth.via === 'key' && !auth.key.scopes.includes('payments:write')) error(403, 'FORBIDDEN', 'Insufficient API key scope');
			const idem = req.headers['idempotency-key'];
			if (!idem) error(400, 'INVALID_IDEMPOTENCY_KEY', 'Idempotency-Key is required');
			const body = await readBody(req);
			const orderRef = String(body?.order_ref || '').trim();
			const amount = Number(body?.amount);
			if (!orderRef || !Number.isInteger(amount) || amount < 1 || amount > 1_000_000_000 || body?.currency !== 'IDR' || !['AUTOMATIC', 'MANUAL'].includes(body?.capture_mode)) error(400, 'VALIDATION_ERROR', 'Invalid payment request');
			const idemKey = `${auth.merchant_id}:payments:create:${idem}`;
			if (idempotency.has(idemKey)) {
				const existing = idempotency.get(idemKey);
				if (existing.fingerprint !== JSON.stringify(body)) error(409, 'IDEMPOTENCY_CONFLICT', 'Idempotency key was already used for a different request');
				return ok(res, existing.response, existing.status);
			}
			const orderKey = `${auth.merchant_id}:${orderRef}`;
			if (orderIndex.has(orderKey)) error(409, 'ORDER_ALREADY_EXISTS', 'A payment intent already exists for this order');
			const id = nextId();
			const createdAt = now();
			const expiresAt = new Date(Date.now() + 30 * 60 * 1000).toISOString();
			const payment = {
				id, merchant_id: auth.merchant_id, order_ref: orderRef, amount, currency: 'IDR', capture_mode: body.capture_mode, description: body.description ?? null,
				status: 'REQUIRES_PAYMENT', version: 1, created_at: createdAt, expires_at: expiresAt,
				attempts: [], refund_totals: { reserved: 0, succeeded: 0, failed: 0 }, refundable_amount: 0, settlement_summary: null
			};
			const response = { ...paymentView(payment), checkout_url: `http://localhost:4173/checkout/mock-token-${id}` };
			payments.set(id, payment);
			orderIndex.set(orderKey, id);
			idempotency.set(idemKey, { fingerprint: JSON.stringify(body), response, status: 201 });
			return ok(res, response, 201);
		}

		if (method === 'GET' && path === '/api/v1/payments') {
			const auth = merchantAuth(req, url, false);
			let list = [...payments.values()].filter((p) => p.merchant_id === auth.merchant_id);
			const status = url.searchParams.get('status');
			const orderRef = url.searchParams.get('order_ref');
			if (status) list = list.filter((p) => p.status === status);
			if (orderRef) list = list.filter((p) => p.order_ref === orderRef);
			const limit = Math.min(100, Math.max(1, Number(url.searchParams.get('limit') || 25)));
			list.sort((a, b) => (b.created_at + b.id).localeCompare(a.created_at + a.id));
			const sliced = list.slice(0, limit).map(paymentView);
			return send(res, 200, { data: sliced, next_cursor: list.length > limit ? sliced.at(-1)?.id ?? null : null });
		}
		if ((match = path.match(/^\/api\/v1\/payments\/([^/]+)$/)) && method === 'GET') {
			const auth = merchantAuth(req, url, false);
			const payment = payments.get(match[1]);
			if (!payment || payment.merchant_id !== auth.merchant_id) error(404, 'NOT_FOUND', 'Data not found');
			return ok(res, paymentDetail(payment));
		}
		if ((match = path.match(/^\/api\/v1\/payments\/([^/]+)\/capture$/)) && method === 'POST') {
			const auth = merchantAuth(req, url, true);
			if (auth.via === 'key' && !auth.key.scopes.includes('payments:write')) error(403, 'FORBIDDEN', 'Insufficient API key scope');
			const payment = payments.get(match[1]);
			if (!payment || payment.merchant_id !== auth.merchant_id) error(404, 'NOT_FOUND', 'Data not found');
			if (payment.status !== 'AUTHORIZED') error(409, 'STATE_CONFLICT', 'The resource is in a conflicting state');
			payment.status = 'PROCESSING';
			payment.version += 1;
			const operationId = nextId('opcap');
			setTimeout(() => {
				if (payment.status !== 'PROCESSING') return;
				payment.status = 'SUCCEEDED';
				payment.version += 1;
				const attempt = payment.attempts.find((item) => item.status === 'AUTHORIZED');
				const attemptId = attempt?.id ?? nextId();
				if (attempt) { attempt.status = 'CAPTURED'; attempt.updated_at = now(); }
				else payment.attempts.push({ id: attemptId, status: 'CAPTURED', created_at: now(), updated_at: now() });
				payment.refundable_amount = payment.amount;
				payment.settlement_summary = { settlement_state: 'PENDING', gross_amount: payment.amount, refunded_before_settlement: 0, settled_amount: 0, fee_amount: 0, net_amount: 0 };
				const balance = balancesFor(payment.merchant_id);
				balance.pending += payment.amount;
				addLedger(payment.merchant_id, 'PAYMENT_ATTEMPT', attemptId, 'CAPTURE', 'MERCHANT_PENDING', 'CREDIT', payment.amount);
			}, 600);
			idempotency.set(`${auth.merchant_id}:capture:${payment.id}:${operationId}`, {});
			return ok(res, { payment_id: payment.id, status: 'PROCESSING', operation_id: operationId }, 202);
		}
		if ((match = path.match(/^\/api\/v1\/payments\/([^/]+)\/cancel$/)) && method === 'POST') {
			const auth = merchantAuth(req, url, true);
			if (auth.via === 'key' && !auth.key.scopes.includes('payments:write')) error(403, 'FORBIDDEN', 'Insufficient API key scope');
			const payment = payments.get(match[1]);
			if (!payment || payment.merchant_id !== auth.merchant_id) error(404, 'NOT_FOUND', 'Data not found');
			if (!['REQUIRES_PAYMENT', 'PROCESSING', 'AUTHORIZED'].includes(payment.status)) error(409, 'STATE_CONFLICT', 'The resource is in a conflicting state');
			if (payment.status === 'REQUIRES_PAYMENT') {
				payment.status = 'CANCELED';
				payment.version += 1;
				return ok(res, { payment_id: payment.id, status: 'CANCELED', operation_id: null });
			}
			const operationId = nextId('opvoid');
			if (payment.status === 'AUTHORIZED') {
				payment.status = 'PROCESSING';
				payment.version += 1;
				setTimeout(() => {
					if (payment.status !== 'PROCESSING') return;
					payment.status = 'CANCELED';
					payment.version += 1;
					const attempt = payment.attempts.find((item) => item.status === 'AUTHORIZED');
					if (attempt) { attempt.status = 'VOIDED'; attempt.updated_at = now(); }
				}, 500);
				return ok(res, { payment_id: payment.id, status: 'PROCESSING', operation_id: operationId }, 202);
			}
			return ok(res, { payment_id: payment.id, status: payment.status, operation_id: null });
		}
		if ((match = path.match(/^\/api\/v1\/payments\/([^/]+)\/refunds$/)) && method === 'POST') {
			const auth = merchantAuth(req, url, true);
			const payment = payments.get(match[1]);
			if (!payment || payment.merchant_id !== auth.merchant_id) error(404, 'NOT_FOUND', 'Data not found');
			if (payment.status !== 'SUCCEEDED') error(409, 'PAYMENT_NOT_CAPTURED', 'Only captured payments can be refunded');
			const idem = req.headers['idempotency-key'];
			if (!idem) error(400, 'INVALID_IDEMPOTENCY_KEY', 'Idempotency-Key is required');
			const body = await readBody(req);
			const idemKey = `${auth.merchant_id}:refunds:create:${idem}`;
			if (idempotency.has(idemKey)) {
				const existing = idempotency.get(idemKey);
				if (existing.fingerprint !== JSON.stringify(body)) error(409, 'IDEMPOTENCY_CONFLICT', 'Idempotency key was already used for a different request');
				return ok(res, existing.response, existing.status);
			}
			const amount = Number(body?.amount);
			if (!Number.isInteger(amount) || amount < 1) error(400, 'VALIDATION_ERROR', 'Invalid refund amount');
			if (amount > payment.refundable_amount) error(409, 'REFUND_EXCEEDS_CAPTURE', 'Refund exceeds the remaining captured amount');
			const refund = { id: nextId(), payment_id: payment.id, merchant_id: auth.merchant_id, amount, currency: 'IDR', reason: body?.reason ?? null, status: 'REQUESTED', funding_bucket: 'PRE_SETTLEMENT', created_at: now(), updated_at: now() };
			refunds.set(refund.id, refund);
			payment.refund_totals.reserved += amount;
			payment.refundable_amount -= amount;
			const balance = balancesFor(auth.merchant_id);
			balance.pending -= amount;
			balance.refund_reserved += amount;
			idempotency.set(idemKey, { fingerprint: JSON.stringify(body), response: refund, status: 202 });
			setTimeout(() => {
				if (refund.status !== 'REQUESTED') return;
				refund.status = 'SUCCEEDED';
				refund.updated_at = now();
				payment.refund_totals.reserved -= amount;
				payment.refund_totals.succeeded += amount;
				const b = balancesFor(auth.merchant_id);
				b.refund_reserved -= amount;
				addLedger(auth.merchant_id, 'REFUND', refund.id, 'CONFIRM', 'MERCHANT_REFUND_RESERVED', 'DEBIT', amount);
			}, 500);
			return ok(res, refund, 202);
		}
		if (method === 'GET' && path === '/api/v1/refunds/export') {
			const auth = merchantAuth(req, url, false);
			const rows = [...refunds.values()].filter((r) => r.merchant_id === auth.merchant_id);
			const body = ['id,payment_id,amount,currency,status,created_at', ...rows.map((r) => [r.id, r.payment_id, r.amount, r.currency, r.status, r.created_at].join(','))].join('\n') + '\n';
			return csv(res, 'refunds.csv', body);
		}
		if (method === 'GET' && path === '/api/v1/refunds') {
			const auth = merchantAuth(req, url, false);
			const filter = url.searchParams.get('payment_id');
			const list = [...refunds.values()].filter((r) => r.merchant_id === auth.merchant_id && (!filter || r.payment_id === filter)).sort((a, b) => (b.created_at + b.id).localeCompare(a.created_at + a.id));
			return send(res, 200, { data: list, next_cursor: null });
		}
		if ((match = path.match(/^\/api\/v1\/refunds\/([^/]+)$/)) && method === 'GET') {
			const auth = merchantAuth(req, url, false);
			const refund = refunds.get(match[1]);
			if (!refund || refund.merchant_id !== auth.merchant_id) error(404, 'NOT_FOUND', 'Data not found');
			return ok(res, refund);
		}
		if (method === 'GET' && path === '/api/v1/balances') {
			const auth = merchantAuth(req, url, false);
			const b = balancesFor(auth.merchant_id);
			return ok(res, { merchant_id: auth.merchant_id, currency: 'IDR', ...b, as_of: now() });
		}
		if (method === 'GET' && path === '/api/v1/ledger') {
			const auth = merchantAuth(req, url, false);
			const limit = Math.min(1000, Math.max(1, Number(url.searchParams.get('limit') || 100)));
			const list = ledger.filter((e) => e.merchant_id === auth.merchant_id).slice().reverse().slice(0, limit);
			return send(res, 200, { data: list, next_cursor: null });
		}
		if (method === 'GET' && path === '/api/v1/ledger/export') {
			const auth = merchantAuth(req, url, false);
			const rows = ledger.filter((e) => e.merchant_id === auth.merchant_id).map((e) => [e.id, e.journal_id, e.source_type, e.source_id, e.posting_kind, e.account_type, e.direction, e.amount, e.currency, e.created_at].join(','));
			const csv = ['entry_id,journal_id,source_type,source_id,posting_kind,account_type,direction,amount,currency,created_at', ...rows].join('\n') + '\n';
			res.writeHead(200, { 'content-type': 'text/csv; charset=utf-8', 'content-disposition': 'attachment; filename="ledger.csv"', 'cache-control': 'no-store', 'x-request-id': nextId('req') });
			return res.end(csv);
		}
		if (method === 'GET' && path === '/api/v1/settlements/export') {
			const auth = merchantAuth(req, url, false);
			const rows = settlements.filter((x) => x.merchant_id === auth.merchant_id);
			const body = ['id,provider_id,eligible_amount,fee_amount,net_amount,status', ...rows.map((x) => [x.id, x.provider_id, x.eligible_amount, x.fee_amount, x.net_amount, x.status].join(','))].join('\n') + '\n';
			return csv(res, 'settlements.csv', body);
		}
		if (method === 'GET' && path === '/api/v1/settlements') {
			const auth = merchantAuth(req, url, false);
			return send(res, 200, { data: settlements.filter((s) => s.merchant_id === auth.merchant_id), next_cursor: null });
		}
		if ((match = path.match(/^\/api\/v1\/settlements\/([^/]+)$/)) && method === 'GET') {
			const auth = merchantAuth(req, url, false);
			const item = settlements.find((s) => s.id === match[1] && s.merchant_id === auth.merchant_id);
			if (!item) error(404, 'NOT_FOUND', 'Data not found');
			return ok(res, item);
		}
		if (method === 'POST' && path === '/api/v1/payouts') {
			const auth = merchantAuth(req, url, true);
			const idem = req.headers['idempotency-key'];
			if (!idem) error(400, 'INVALID_IDEMPOTENCY_KEY', 'Idempotency-Key is required');
			const body = await readBody(req);
			const idemKey = `${auth.merchant_id}:payouts:create:${idem}`;
			if (idempotency.has(idemKey)) {
				const existing = idempotency.get(idemKey);
				if (existing.fingerprint !== JSON.stringify(body)) error(409, 'IDEMPOTENCY_CONFLICT', 'Idempotency key was already used for a different request');
				return ok(res, existing.response, existing.status);
			}
			const amount = Number(body?.amount);
			if (!Number.isInteger(amount) || amount < 1) error(400, 'VALIDATION_ERROR', 'Invalid payout amount');
			const balance = balancesFor(auth.merchant_id);
			if (amount > balance.available) error(409, 'INSUFFICIENT_BALANCE', 'Insufficient balance');
			const payout = { id: nextId(), merchant_id: auth.merchant_id, amount, currency: 'IDR', status: 'REQUESTED', created_at: now(), updated_at: now() };
			payouts.set(payout.id, payout);
			balance.available -= amount;
			balance.payout_reserved += amount;
			idempotency.set(idemKey, { fingerprint: JSON.stringify(body), response: payout, status: 202 });
			setTimeout(() => {
				if (payout.status !== 'REQUESTED') return;
				payout.status = 'SUCCEEDED';
				payout.updated_at = now();
				const b = balancesFor(auth.merchant_id);
				b.payout_reserved -= amount;
				addLedger(auth.merchant_id, 'PAYOUT', payout.id, 'CONFIRM', 'MERCHANT_PAYOUT_RESERVED', 'DEBIT', amount);
			}, 500);
			return ok(res, payout, 202);
		}
		if (method === 'GET' && path === '/api/v1/payouts/export') {
			const auth = merchantAuth(req, url, false);
			const rows = [...payouts.values()].filter((x) => x.merchant_id === auth.merchant_id);
			const body = ['id,amount,currency,status,created_at', ...rows.map((x) => [x.id, x.amount, x.currency, x.status, x.created_at].join(','))].join('\n') + '\n';
			return csv(res, 'payouts.csv', body);
		}
		if (method === 'GET' && path === '/api/v1/payouts') {
			const auth = merchantAuth(req, url, false);
			const list = [...payouts.values()].filter((p) => p.merchant_id === auth.merchant_id).sort((a, b) => (b.created_at + b.id).localeCompare(a.created_at + a.id));
			return send(res, 200, { data: list, next_cursor: null });
		}
		if ((match = path.match(/^\/api\/v1\/payouts\/([^/]+)$/)) && method === 'GET') {
			const auth = merchantAuth(req, url, false);
			const payout = payouts.get(match[1]);
			if (!payout || payout.merchant_id !== auth.merchant_id) error(404, 'NOT_FOUND', 'Data not found');
			return ok(res, payout);
		}
		if (method === 'GET' && path === '/api/v1/analytics') {
			const auth = merchantAuth(req, url, false);
			const bucket = url.searchParams.get('bucket') || 'day';
			if (bucket !== 'day') error(400, 'INVALID_QUERY', 'Invalid query');
			const fromParam = url.searchParams.get('from');
			const beforeParam = url.searchParams.get('before');
			const before = beforeParam ? new Date(beforeParam) : new Date();
			const from = fromParam ? new Date(fromParam) : new Date(before.getTime() - 30 * 24 * 60 * 60 * 1000);
			if (Number.isNaN(from.getTime()) || Number.isNaN(before.getTime()) || from >= before) error(400, 'INVALID_QUERY', 'Invalid query');
			const cohort = [...payments.values()].filter((p) => p.merchant_id === auth.merchant_id && new Date(p.created_at) >= from && new Date(p.created_at) < before);
			const intents = cohort.length;
			const succeeded = cohort.filter((p) => p.status === 'SUCCEEDED').length;
			const unresolved = cohort.filter((p) => ['REQUIRES_PAYMENT', 'PROCESSING', 'AUTHORIZED'].includes(p.status)).length;
			const volume = cohort.reduce((sum, p) => sum + p.amount, 0);
			const succeededVolume = cohort.filter((p) => p.status === 'SUCCEEDED').reduce((sum, p) => sum + p.amount, 0);
			const totals = { intents, succeeded, unresolved, volume, succeeded_volume: succeededVolume, success_rate: intents ? Math.round((succeeded / intents) * 10000) / 10000 : null };
			const bucketStart = new Date(Date.UTC(from.getUTCFullYear(), from.getUTCMonth(), from.getUTCDate())).toISOString();
			const buckets = intents > 0 ? [{ bucket_start: bucketStart, ...totals }] : [];
			return ok(res, { as_of: now(), from: from.toISOString(), before: before.toISOString(), bucket, totals, buckets });
		}
		if (method === 'GET' && path === '/api/v1/routing') {
			merchantAuth(req, url, false);
			return ok(res, routing);
		}
		if (method === 'PUT' && path === '/api/v1/routing') {
			const auth = merchantAuth(req, url, true);
			if (auth.via === 'key' && !auth.key.scopes.includes('payments:write')) error(403, 'FORBIDDEN', 'Insufficient API key scope');
			const body = await readBody(req);
			if (!body || body.version !== routing.version) error(409, 'ROUTING_VERSION_CONFLICT', 'Routing configuration version does not match the latest version');
			if (!Array.isArray(body.rules) || body.rules.length !== routing.providers.length) error(400, 'INVALID_ROUTING', 'rules must include every configured provider');
			if (body.rules.some((rule) => !routing.providers.some((provider) => provider.id === rule.provider_id))) error(400, 'INVALID_ROUTING', 'unknown routing provider');
			if (body.rules.some((rule) => !Number.isInteger(rule.priority) || rule.priority < 0 || rule.priority > 1000000)) error(400, 'INVALID_ROUTING', 'priority must be between 0 and 1000000');
			if (!body.rules.some((rule) => rule.enabled)) error(400, 'INVALID_ROUTING', 'at least one provider must remain enabled');
			routing = {
				version: routing.version + 1,
				source: 'merchant',
				selection: 'lowest_priority_then_provider_id',
				providers: routing.providers
					.map((provider) => {
						const rule = body.rules.find((item) => item.provider_id === provider.id);
						return { ...provider, enabled: Boolean(rule.enabled), priority: rule.priority, overridden: true };
					})
					.sort((a, b) => a.priority - b.priority || a.id.localeCompare(b.id))
			};
			opsAudit.unshift({ id: nextId(), actor_type: 'MERCHANT', actor_id: auth.user?.id ?? auth.key?.id ?? null, action: 'routing.updated', resource_type: 'merchant_routing_config', resource_id: auth.merchant_id, reason: null, metadata: { version: routing.version }, created_at: now() });
			return ok(res, routing);
		}

		// Webhooks
		if (path === '/api/v1/webhook-endpoints' && method === 'GET') {
			const auth = merchantAuth(req, url, false);
			return send(res, 200, { data: [...webhookEndpoints.values()].filter((e) => e.merchant_id === auth.merchant_id), next_cursor: null });
		}
		if (path === '/api/v1/webhook-endpoints' && method === 'POST') {
			const auth = merchantAuth(req, url, true);
			const body = await readBody(req);
			let parsed;
			try { parsed = new URL(String(body?.url || '')); } catch { parsed = null; }
			if (!parsed || parsed.origin !== 'http://127.0.0.1:9090') error(400, 'WEBHOOK_URL_NOT_ALLOWED', 'Webhook URL must use an allowed origin');
			if (!Array.isArray(body?.event_types) || body.event_types.length === 0) error(400, 'VALIDATION_ERROR', 'Choose at least one event type');
			const id = nextId();
			const secret = `whsec_${randomUUID().replaceAll('-', '')}`;
			const endpoint = { id, merchant_id: auth.merchant_id, url: body.url, event_types: body.event_types, enabled: true, created_at: now(), updated_at: null };
			webhookEndpoints.set(id, endpoint);
			const eventId = nextId('evt');
			deliveries.unshift({
				id: nextId('del'), endpoint_id: id, merchant_id: auth.merchant_id, event_id: eventId, event_type: 'payment.succeeded', status: 'FAILED', attempts: 2, last_status_code: 500, last_error: 'receiver returned HTTP 500', created_at: now(), updated_at: now(), delivered_at: null,
				attemptsHistory: [
					{ id: nextId('att'), delivery_id: '', attempt_no: 1, outcome: 'RETRYABLE', status_code: 500, error: 'receiver returned HTTP 500', duration_ms: 12, created_at: now() },
					{ id: nextId('att'), delivery_id: '', attempt_no: 2, outcome: 'PERMANENT_FAILURE', status_code: 500, error: 'receiver returned HTTP 500', duration_ms: 14, created_at: now() }
				]
			});
			return ok(res, { ...endpoint, secret }, 201);
		}
		if ((match = path.match(/^\/api\/v1\/webhook-endpoints\/([^/]+)\/test$/)) && method === 'POST') {
			const auth = merchantAuth(req, url, true);
			const endpoint = webhookEndpoints.get(match[1]);
			if (!endpoint || endpoint.merchant_id !== auth.merchant_id) error(404, 'NOT_FOUND', 'Data not found');
			if (!endpoint.enabled) error(409, 'STATE_CONFLICT', 'The resource is in a conflicting state');
			const delivery = {
				id: nextId('del'), endpoint_id: endpoint.id, merchant_id: auth.merchant_id, event_id: nextId('evt'),
				event_type: 'webhook.test', status: 'PENDING', attempts: 0, last_status_code: null, last_error: null,
				created_at: now(), updated_at: now(), delivered_at: null, attemptsHistory: []
			};
			deliveries.unshift(delivery);
			setTimeout(() => {
				delivery.status = 'SUCCEEDED';
				delivery.attempts = 1;
				delivery.last_status_code = 200;
				delivery.updated_at = now();
				delivery.delivered_at = now();
				delivery.attemptsHistory.push({ id: nextId('att'), delivery_id: delivery.id, attempt_no: 1, outcome: 'DELIVERED', status_code: 200, error: null, duration_ms: 12, created_at: now() });
			}, 400);
			return ok(res, delivery, 202);
		}
		if ((match = path.match(/^\/api\/v1\/webhook-endpoints\/([^/]+)\/rotate-secret$/)) && method === 'POST') {
			const auth = merchantAuth(req, url, true);
			const endpoint = webhookEndpoints.get(match[1]);
			if (!endpoint || endpoint.merchant_id !== auth.merchant_id) error(404, 'NOT_FOUND', 'Data not found');
			endpoint.updated_at = now();
			return ok(res, { ...endpoint, secret: `whsec_${randomUUID().replaceAll('-', '')}` });
		}
		if ((match = path.match(/^\/api\/v1\/webhook-endpoints\/([^/]+)$/))) {
			const auth = merchantAuth(req, url, method !== 'GET');
			const endpoint = webhookEndpoints.get(match[1]);
			if (!endpoint || endpoint.merchant_id !== auth.merchant_id) error(404, 'NOT_FOUND', 'Data not found');
			if (method === 'PATCH') {
				const body = await readBody(req);
				if (body?.url) endpoint.url = body.url;
				if (Array.isArray(body?.event_types)) endpoint.event_types = body.event_types;
				if (typeof body?.enabled === 'boolean') endpoint.enabled = body.enabled;
				endpoint.updated_at = now();
				return ok(res, endpoint);
			}
			if (method === 'DELETE') {
				endpoint.enabled = false;
				endpoint.updated_at = now();
				return send(res, 204, undefined);
			}
		}
		if (path === '/api/v1/webhook-deliveries' && method === 'GET') {
			const auth = merchantAuth(req, url, false);
			const endpointFilter = url.searchParams.get('endpoint_id');
			const typeFilter = url.searchParams.get('event_type');
			const list = deliveries.filter((d) => d.merchant_id === auth.merchant_id && (!endpointFilter || d.endpoint_id === endpointFilter) && (!typeFilter || d.event_type === typeFilter)).map(({ attemptsHistory: _h, ...d }) => d);
			return send(res, 200, { data: list, next_cursor: null });
		}
		if ((match = path.match(/^\/api\/v1\/webhook-deliveries\/([^/]+)$/)) && method === 'GET') {
			const auth = merchantAuth(req, url, false);
			const delivery = deliveries.find((d) => d.id === match[1] && d.merchant_id === auth.merchant_id);
			if (!delivery) error(404, 'NOT_FOUND', 'Data not found');
			const { attemptsHistory, ...rest } = delivery;
			return ok(res, { delivery: rest, attempts: attemptsHistory.map((a) => ({ ...a, delivery_id: delivery.id })) });
		}
		if ((match = path.match(/^\/api\/v1\/webhook-deliveries\/([^/]+)\/replay$/)) && method === 'POST') {
			const auth = merchantAuth(req, url, true);
			const delivery = deliveries.find((d) => d.id === match[1] && d.merchant_id === auth.merchant_id);
			if (!delivery) error(404, 'NOT_FOUND', 'Data not found');
			delivery.status = 'PENDING';
			delivery.updated_at = now();
			opsAudit.unshift({ id: nextId('aud'), actor_type: 'MERCHANT', actor_id: auth.merchant_id, action: 'webhook_delivery.replayed', resource_type: 'webhook_delivery', resource_id: delivery.id, reason: null, metadata: { merchant_id: auth.merchant_id }, created_at: now() });
			const { attemptsHistory, ...rest } = delivery;
			return ok(res, rest, 202);
		}

		// Operator API
		if (path.startsWith('/api/v1/ops/')) {
			requireOps(req);
			if (path === '/api/v1/ops/providers' && method === 'GET') return ok(res, { version: 1, providers: opsProviders });
			if ((match = path.match(/^\/api\/v1\/ops\/providers\/([^/]+)\/faults$/)) && method === 'POST') {
				const body = await readBody(req);
				if (!opsProviders.some((p) => p.id === match[1])) error(404, 'NOT_FOUND', 'Provider not found');
				const result = { id: nextId('fault'), scenario: body?.scenario, operation_id: body?.operation_id ?? null, remaining: body?.count ?? 1, delay_ms: body?.delay_ms ?? null };
				opsAudit.unshift({ id: nextId('aud'), actor_type: 'OPERATOR', actor_id: 'operator', action: 'provider.fault_configured', resource_type: 'provider', resource_id: match[1], reason: null, metadata: { scenario: body?.scenario }, created_at: now() });
				return ok(res, result, 201);
			}
			if (path === '/api/v1/ops/jobs' && method === 'GET') return ok(res, { provider_jobs: providerJobs, jobs: durableJobs });
			if ((match = path.match(/^\/api\/v1\/ops\/jobs\/([^/]+)\/replay$/)) && method === 'POST') {
				const job = providerJobs.find((j) => j.operation_id === match[1]) || durableJobs.find((j) => j.id === match[1]);
				if (!job) error(404, 'NOT_FOUND', 'Data not found');
				opsAudit.unshift({ id: nextId('aud'), actor_type: 'OPERATOR', actor_id: 'operator', action: job.operation_id ? 'provider_job.replayed' : 'job.replayed', resource_type: job.operation_id ? 'provider_operation' : 'job', resource_id: match[1], reason: null, metadata: {}, created_at: now() });
				return send(res, 202, undefined);
			}
			if (path === '/api/v1/ops/reconciliation' && method === 'GET') return send(res, 200, { data: opsCases, next_cursor: null });
			if ((match = path.match(/^\/api\/v1\/ops\/reconciliation\/([^/]+)\/recheck$/)) && method === 'POST') {
				const item = opsCases.find((c) => c.id === match[1]);
				if (!item) error(404, 'NOT_FOUND', 'Data not found');
				item.status = 'INVESTIGATING';
				item.last_checked_at = now();
				item.updated_at = now();
				item.evidence = { ...item.evidence, provider_check: { status: 200, body: { operation_id: item.entity_id, status: 'SUCCEEDED', checked_at: now() } } };
				opsAudit.unshift({ id: nextId('aud'), actor_type: 'OPERATOR', actor_id: 'operator', action: 'reconciliation.rechecked', resource_type: 'reconciliation_case', resource_id: item.id, reason: null, metadata: { case_type: item.case_type }, created_at: now() });
				return ok(res, item);
			}
			if ((match = path.match(/^\/api\/v1\/ops\/reconciliation\/([^/]+)\/resolve$/)) && method === 'POST') {
				const body = await readBody(req);
				const reason = String(body?.reason || '').trim();
				if (!reason) error(400, 'VALIDATION_ERROR', 'Invalid webhook endpoint request');
				const item = opsCases.find((c) => c.id === match[1]);
				if (!item) error(404, 'NOT_FOUND', 'Data not found');
				item.status = 'RESOLVED';
				item.resolution_reason = reason;
				item.resolved_by = 'operator';
				item.resolved_at = now();
				item.updated_at = now();
				opsAudit.unshift({ id: nextId('aud'), actor_type: 'OPERATOR', actor_id: 'operator', action: 'reconciliation.resolved', resource_type: 'reconciliation_case', resource_id: item.id, reason, metadata: { case_type: item.case_type }, created_at: now() });
				return ok(res, item);
			}
			if (path === '/api/v1/ops/audit' && method === 'GET') return send(res, 200, { data: opsAudit, next_cursor: null });
		}

		error(404, 'NOT_FOUND', 'Route not found');
	} catch (err) {
		if (err && err.status) return fail(res, err.status, err.code || 'REQUEST_FAILED', err.message || 'Request failed');
		console.error('mock API error', err);
		return fail(res, 500, 'INTERNAL_SERVER_ERROR', 'Mock API failure');
	}
});

server.listen(PORT, '127.0.0.1', () => {
	console.log(`Mock API listening on http://127.0.0.1:${PORT}`);
});
