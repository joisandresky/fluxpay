import { API_BASE_URL } from '$app/env/private';
import type { RequestEvent } from '@sveltejs/kit';

export function apiBaseUrl(): string {
	return API_BASE_URL.replace(/\/+$/, '');
}

export function forwardHeaders(request: Request, extra: Record<string, string> = {}): Headers {
	const headers = new Headers();
	for (const name of [
		'cookie',
		'origin',
		'authorization',
		'content-type',
		'accept',
		'idempotency-key',
		'x-request-id'
	]) {
		const value = request.headers.get(name);
		if (value) headers.set(name, value);
	}
	for (const [key, value] of Object.entries(extra)) headers.set(key, value);
	return headers;
}

export async function serverApiFetch<T>(
	event: RequestEvent,
	path: string,
	init: RequestInit = {}
): Promise<{ status: number; data: T | null; body: unknown }> {
	const headers = forwardHeaders(event.request, {
		cookie: event.request.headers.get('cookie') ?? event.cookies.getAll().map((c) => `${c.name}=${c.value}`).join('; ')
	});
	if (init.headers) {
		new Headers(init.headers).forEach((value, key) => headers.set(key, value));
	}
	const response = await fetch(`${apiBaseUrl()}/api/v1${path}`, {
		...init,
		headers,
		redirect: 'manual'
	});
	const text = await response.text();
	let body: unknown = null;
	if (text) {
		try {
			body = JSON.parse(text);
		} catch {
			body = null;
		}
	}
	const data = (body as { data?: T } | null)?.data ?? null;
	return { status: response.status, data, body };
}

export async function copyResponseHeaders(source: Response): Promise<Headers> {
	const headers = new Headers();
	const allow = [
		'content-type',
		'cache-control',
		'x-request-id',
		'content-disposition',
		'referrer-policy',
		'content-security-policy',
		'x-content-type-options',
		'retry-after'
	];
	for (const name of allow) {
		const value = source.headers.get(name);
		if (value) headers.set(name, value);
	}
	const cookies =
		typeof source.headers.getSetCookie === 'function'
			? source.headers.getSetCookie()
			: source.headers.get('set-cookie')
				? [source.headers.get('set-cookie') as string]
				: [];
	for (const cookie of cookies) {
		// Widen the session cookie path from the API namespace so SvelteKit server loads can
		// read the HttpOnly session cookie for authenticated dashboard routes.
		headers.append(
			'set-cookie',
			cookie.replace(/;\s*Path=\/api\/v1\b/i, '; Path=/')
		);
	}
	return headers;
}
