import http from 'k6/http';
import { check } from 'k6';
import { Counter, Rate, Trend } from 'k6/metrics';

const BASE_URL = __ENV.BASE_URL || 'http://127.0.0.1:8080';
const API_KEY = __ENV.API_KEY || '';
const ORDER_REF = __ENV.ORDER_REF || 'k6-replay-order';
const IDEMPOTENCY_KEY = __ENV.IDEMPOTENCY_KEY || 'k6-replay-fixed-key';
if (!API_KEY) throw new Error('API_KEY env is required');

const duration = new Trend('fluxpay_replay_duration_ms', true);
const replayed = new Counter('fluxpay_replayed_requests');
const failed = new Rate('fluxpay_replay_failed');

export const options = {
	scenarios: {
		replay: {
			executor: 'constant-vus',
			vus: Number(__ENV.VUS || 20),
			duration: __ENV.DURATION || '15s'
		}
	},
	summaryTrendStats: ['avg', 'min', 'med', 'p(90)', 'p(95)', 'p(99)', 'max'],
	thresholds: {
		fluxpay_replay_failed: ['rate<0.01']
	}
};

export default function () {
	const payload = JSON.stringify({
		order_ref: ORDER_REF,
		amount: 150000,
		currency: 'IDR',
		capture_mode: 'AUTOMATIC',
		description: 'k6 duplicate idempotency baseline'
	});
	const response = http.post(`${BASE_URL}/api/v1/payments`, payload, {
		headers: {
			Authorization: `Bearer ${API_KEY}`,
			'Content-Type': 'application/json',
			'Idempotency-Key': IDEMPOTENCY_KEY
		},
		tags: { route: 'replay_payment' }
	});
	duration.add(response.timings.duration);
	const ok = check(response, {
		'status is 201': (res) => res.status === 201,
		'same payment id': (res) => {
			try {
				return res.json('data.order_ref') === ORDER_REF;
			} catch {
				return false;
			}
		}
	});
	failed.add(!ok);
	if (ok) replayed.add(1);
}
