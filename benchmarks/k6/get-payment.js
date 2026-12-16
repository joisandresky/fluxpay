import http from 'k6/http';
import { check } from 'k6';
import { Trend, Rate } from 'k6/metrics';

const BASE_URL = __ENV.BASE_URL || 'http://127.0.0.1:8080';
const API_KEY = __ENV.API_KEY || '';
const PAYMENT_ID = __ENV.PAYMENT_ID || '';
if (!API_KEY) throw new Error('API_KEY env is required');
if (!PAYMENT_ID) throw new Error('PAYMENT_ID env is required');

const getDuration = new Trend('fluxpay_get_duration_ms', true);
const failed = new Rate('fluxpay_get_failed');

export const options = {
	scenarios: {
		steady: {
			executor: 'constant-vus',
			vus: Number(__ENV.VUS || 20),
			duration: __ENV.DURATION || '15s'
		}
	},
	summaryTrendStats: ['avg', 'min', 'med', 'p(90)', 'p(95)', 'p(99)', 'max'],
	thresholds: {
		fluxpay_get_failed: ['rate<0.01']
	}
};

export default function () {
	const response = http.get(`${BASE_URL}/api/v1/payments/${PAYMENT_ID}`, {
		headers: { Authorization: `Bearer ${API_KEY}` },
		tags: { route: 'get_payment' }
	});
	getDuration.add(response.timings.duration);
	const ok = check(response, { 'status is 200': (res) => res.status === 200 });
	failed.add(!ok);
}
