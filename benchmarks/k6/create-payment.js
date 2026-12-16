import http from 'k6/http';
import { check } from 'k6';
import { Counter, Rate, Trend } from 'k6/metrics';

const BASE_URL = __ENV.BASE_URL || 'http://127.0.0.1:8080';
const API_KEY = __ENV.API_KEY || '';
if (!API_KEY) throw new Error('API_KEY env is required');

const createDuration = new Trend('fluxpay_create_duration_ms', true);
const created = new Counter('fluxpay_payments_created');
const failed = new Rate('fluxpay_create_failed');

export const options = {
	scenarios: {
		steady: {
			executor: 'constant-vus',
			vus: Number(__ENV.VUS || 10),
			duration: __ENV.DURATION || '30s'
		}
	},
	summaryTrendStats: ['avg', 'min', 'med', 'p(90)', 'p(95)', 'p(99)', 'max'],
	thresholds: {
		fluxpay_create_failed: ['rate<0.01']
	}
};

export default function () {
	const unique = `${__VU}-${__ITER}-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
	const payload = JSON.stringify({
		order_ref: `bench-${unique}`,
		amount: 150000,
		currency: 'IDR',
		capture_mode: 'AUTOMATIC',
		description: 'k6 create-payment baseline'
	});
	const response = http.post(`${BASE_URL}/api/v1/payments`, payload, {
		headers: {
			Authorization: `Bearer ${API_KEY}`,
			'Content-Type': 'application/json',
			'Idempotency-Key': `k6-${unique}`
		},
		tags: { route: 'create_payment' }
	});
	createDuration.add(response.timings.duration);
	const ok = check(response, { 'status is 201': (res) => res.status === 201 });
	failed.add(!ok);
	if (ok) created.add(1);
}
