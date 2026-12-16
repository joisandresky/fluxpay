export interface ApiErrorShape {
	code?: string;
	message?: string;
	request_id?: string;
}

export class ApiError extends Error {
	status: number;
	code: string;
	requestId: string | null;

	constructor(status: number, message: string, code = 'REQUEST_FAILED', requestId: string | null = null) {
		super(message);
		this.name = 'ApiError';
		this.status = status;
		this.code = code;
		this.requestId = requestId;
	}
}

export function parseApiError(status: number, body: unknown, requestIdHeader: string | null): ApiError {
	const error = (body as { error?: ApiErrorShape } | null)?.error;
	return new ApiError(
		status,
		error?.message ?? `Request failed with status ${status}`,
		error?.code ?? 'REQUEST_FAILED',
		error?.request_id ?? requestIdHeader
	);
}

export function describeError(error: unknown): string {
	if (error instanceof Error) return error.message;
	return 'Something went wrong';
}

export function errorCode(error: unknown): string | null {
	return error instanceof ApiError ? error.code : null;
}

export function errorRequestId(error: unknown): string | null {
	return error instanceof ApiError ? error.requestId : null;
}
