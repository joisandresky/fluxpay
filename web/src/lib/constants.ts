export const API_KEY_SCOPES = [
	'payments:read',
	'payments:write',
	'refunds:read',
	'refunds:write',
	'balances:read',
	'payouts:read',
	'payouts:write',
	'webhooks:manage'
] as const;

export const WEBHOOK_EVENT_TYPES = [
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
] as const;

export const PAYMENT_STATUSES = [
	'REQUIRES_PAYMENT',
	'PROCESSING',
	'AUTHORIZED',
	'SUCCEEDED',
	'CANCELED',
	'EXPIRED'
] as const;
