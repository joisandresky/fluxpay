import http from 'k6/http';
import { check, sleep } from 'k6';
import { Counter, Rate, Trend } from 'k6/metrics';

const BASE_URL = __ENV.BASE_URL || 'http://127.0.0.1:8080';
const API_KEY = __ENV.API_KEY || '';
if (!API_KEY) throw new Error('API_KEY env is required');

const workflowDuration = new Trend('fluxpay_workflow_duration_ms', true);
const confirmedDuration = new Trend('fluxpay_confirm_to_succeeded_ms', true);
const completed = new Counter('fluxpay_workflows_completed');
const failed = new Rate('fluxpay_workflow_failed');

export const options = {
	scenarios: {
		workflow: {
			executor: 'constant-vus',
			vus: Number(__ENV.VUS || 5),
			duration: __ENV.DURATION || '15s'
		}
	},
	summaryTrendStats: ['avg', 'min', 'med', 'p(90)', 'p(95)', 'p(99)', 'max'],
	thresholds: {
		fluxpay_workflow_failed: ['rate<0.01']
	}
};

export default function () {
	const started = Date.now();
	const unique = `${__VU}-${__ITER}-${started}-${Math.random().toString(36).slice(2, 8)}`;
	const create = http.post(
		`${BASE_URL}/api/v1/payments`,
		JSON.stringify({
			order_ref: `workflow-${unique}`,
			amount: 150000,
			currency: 'IDR',
			capture_mode: 'AUTOMATIC'
		}),
		{
			headers: {
				Authorization: `Bearer ${API_KEY}`,
				'Content-Type': 'application/json',
				'Idempotency-Key': `workflow-${unique}`
			},
			tags: { route: 'workflow_create' }
		}
	);
	let ok = check(create, { 'create 201': (res) => res.status === 201 });
	if (!ok) {
		failed.add(true);
		return;
	}
	const payment = create.json('data');
	const token = String(payment.checkout_url).split('/').pop();
	const confirm = http.post(
		`${BASE_URL}/api/v1/checkout/${token}/confirm`,
		JSON.stringify({ method: 'CARD_TEST' }),
		{ headers: { 'Content-Type': 'application/json' }, tags: { route: 'workflow_confirm' } }
	);
	const confirmedAt = Date.now();
	ok = check(confirm, { 'confirm 202': (res) => res.status === 202 });
	if (!ok) {
		failed.add(true);
		workflowDuration.add(Date.now() - started);
		return;
	}
	let status = '';
	let final = false;
	for (let attempt = 0; attempt < 100; attempt++) {
		const poll = http.get(`${BASE_URL}/api/v1/payments/${payment.id}`, {
			headers: { Authorization: `Bearer ${API_KEY}` },
			tags: { route: 'workflow_poll' }
		});
		if (poll.status !== 200) {
			failed.add(true);
			workflowDuration.add(Date.now() - started);
			return;
		}
		status = poll.json('data.status');
		if (status === 'SUCCEEDED') {
			final = true;
			break;
		}
		if (status === 'CANCELED' || status === 'EXPIRED') break;
		sleep(0.1);
	}
	const succeeded = check(status, { 'final status SUCCEEDED': (value) => value === 'SUCCEEDED' });
	failed.add(!(final && succeeded));
	workflowDuration.add(Date.now() - started);
	if (final && succeeded) {
		completed.add(1);
		confirmedDuration.add(Date.now() - confirmedAt);
	}
}
