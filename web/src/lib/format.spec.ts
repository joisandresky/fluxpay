import { describe, expect, it } from 'vitest';
import { formatMoney, formatPercent, idempotencyKey, statusLabel, statusTone } from './format.js';

describe('format helpers', () => {
	it('formats whole IDR without decimals', () => {
		const value = formatMoney(150000);
		expect(value).toContain('Rp');
		expect(value).toContain('150.000');
		expect(value).not.toContain(',00');
	});

	it('formats ratios as percentages and renders a dash when missing', () => {
		expect(formatPercent(0.3333)).toBe('33.3%');
		expect(formatPercent(null)).toBe('—');
		expect(formatPercent(1, 0)).toBe('100%');
	});

	it('maps statuses to semantic tones and readable labels', () => {
		expect(statusLabel('REQUIRES_PAYMENT')).toBe('Requires Payment');
		expect(statusTone('SUCCEEDED')).toBe('success');
		expect(statusTone('PROCESSING')).toBe('pending');
		expect(statusTone('FAILED')).toBe('danger');
		expect(statusTone('CAPTURED')).toBe('neutral');
	});

	it('creates prefixed idempotency keys', () => {
		const key = idempotencyKey('refund');
		expect(key.startsWith('refund-')).toBe(true);
		expect(key.length).toBeGreaterThan(8);
		expect(idempotencyKey('payout')).not.toBe(key);
	});
});
