import { ApiError, parseApiError } from './errors';

export interface ApiRequestOptions {
	merchantId?: string | null;
	method?: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE';
	body?: unknown;
	idempotencyKey?: string;
	signal?: AbortSignal;
}

function withQuery(path: string, merchantId?: string | null): string {
	const [pathname, query = ''] = path.split('?');
	const params = new URLSearchParams(query);
	if (merchantId) params.set('merchant_id', merchantId);
	const serialized = params.toString();
	return `/api/v1${pathname}${serialized ? `?${serialized}` : ''}`;
}

async function parseResponse<T>(response: Response): Promise<T> {
	const requestId = response.headers.get('x-request-id');
	if (response.status === 204) return undefined as T;
	const text = await response.text();
	let payload: unknown = null;
	if (text) {
		try {
			payload = JSON.parse(text);
		} catch {
			payload = null;
		}
	}
	if (!response.ok) {
		throw parseApiError(response.status, payload, requestId);
	}
	return payload as T;
}

export async function apiFetch<T>(path: string, options: ApiRequestOptions = {}): Promise<T> {
	const headers = new Headers({ Accept: 'application/json' });
	if (options.body !== undefined) headers.set('Content-Type', 'application/json');
	if (options.idempotencyKey) headers.set('Idempotency-Key', options.idempotencyKey);
	const response = await fetch(withQuery(path, options.merchantId), {
		method: options.method ?? 'GET',
		headers,
		body: options.body !== undefined ? JSON.stringify(options.body) : undefined,
		credentials: 'same-origin',
		signal: options.signal
	});
	return parseResponse<T>(response);
}

export async function apiDownload(path: string, merchantId?: string | null): Promise<Blob> {
	const response = await fetch(withQuery(path, merchantId), {
		method: 'GET',
		credentials: 'same-origin'
	});
	if (!response.ok) {
		const requestId = response.headers.get('x-request-id');
		const text = await response.text();
		let payload: unknown = null;
		if (text) {
			try {
				payload = JSON.parse(text);
			} catch {
				payload = null;
			}
		}
		throw parseApiError(response.status, payload, requestId);
	}
	return response.blob();
}

export async function opsFetch<T>(path: string, options: Omit<ApiRequestOptions, 'merchantId'> = {}): Promise<T> {
	const normalized = path.startsWith('/') ? path : `/${path}`;
	const headers = new Headers({ Accept: 'application/json' });
	if (options.body !== undefined) headers.set('Content-Type', 'application/json');
	const response = await fetch(`/ops-api${normalized}`, {
		method: options.method ?? 'GET',
		headers,
		body: options.body !== undefined ? JSON.stringify(options.body) : undefined,
		credentials: 'same-origin',
		signal: options.signal
	});
	return parseResponse<T>(response);
}

export { ApiError };
