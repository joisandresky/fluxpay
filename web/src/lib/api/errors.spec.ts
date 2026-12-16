import { describe, expect, it } from 'vitest';
import { ApiError, describeError, errorCode, errorRequestId, parseApiError } from './errors.js';

describe('API error parsing', () => {
	it('parses the standard error envelope and falls back to the response request id', () => {
		const error = parseApiError(
			409,
			{ success: false, error: { code: 'INSUFFICIENT_BALANCE', message: 'Insufficient balance' } },
			'req-header-id'
		);
		expect(error).toBeInstanceOf(ApiError);
		expect(error.status).toBe(409);
		expect(error.code).toBe('INSUFFICIENT_BALANCE');
		expect(error.message).toBe('Insufficient balance');
		expect(error.requestId).toBe('req-header-id');
	});

	it('uses envelope request_id when present and safe defaults for malformed bodies', () => {
		const withEnvelopeId = parseApiError(
			400,
			{ success: false, error: { code: 'VALIDATION_ERROR', message: 'Bad input', request_id: 'req-envelope' } },
			'req-header-id'
		);
		expect(withEnvelopeId.requestId).toBe('req-envelope');
		const malformed = parseApiError(503, null, null);
		expect(malformed.code).toBe('REQUEST_FAILED');
		expect(malformed.message).toContain('503');
		expect(malformed.requestId).toBeNull();
	});

	it('describes generic errors', () => {
		expect(describeError(new Error('boom'))).toBe('boom');
		expect(describeError({})).toBe('Something went wrong');
		const error = new ApiError(403, 'Nope', 'OWNER_MEMBERSHIP_REQUIRED', 'req-1');
		expect(errorCode(error)).toBe('OWNER_MEMBERSHIP_REQUIRED');
		expect(errorRequestId(error)).toBe('req-1');
	});
});
