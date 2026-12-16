import type { RequestHandler } from './$types';
import { apiBaseUrl, copyResponseHeaders } from '#lib/server/api.js';
import { decryptOperatorCookie, operatorCookieName } from '#lib/server/operator-session.js';

async function proxy(event: Parameters<RequestHandler>[0]): Promise<Response> {
	const raw = event.cookies.get(operatorCookieName());
	const token = raw ? decryptOperatorCookie(raw) : null;
	if (!token) {
		return new Response(
			JSON.stringify({
				success: false,
				error: { code: 'UNAUTHORIZED', message: 'Operator session is missing or expired', request_id: null }
			}),
			{ status: 401, headers: { 'content-type': 'application/json' } }
		);
	}
	const path = event.params.path;
	const target = `${apiBaseUrl()}/api/v1/ops/${path}${event.url.search}`;
	const headers = new Headers({ accept: 'application/json', authorization: `Bearer ${token}` });
	const contentType = event.request.headers.get('content-type');
	if (contentType) headers.set('content-type', contentType);
	const method = event.request.method;
	let body: ArrayBuffer | undefined;
	if (method !== 'GET' && method !== 'HEAD') {
		const buffer = await event.request.arrayBuffer();
		if (buffer.byteLength > 0) body = buffer;
	}
	let response: Response;
	try {
		response = await fetch(target, { method, headers, body, redirect: 'manual' });
	} catch {
		return new Response(
			JSON.stringify({
				success: false,
				error: { code: 'API_UNAVAILABLE', message: 'FluxPay API is unavailable', request_id: null }
			}),
			{ status: 503, headers: { 'content-type': 'application/json' } }
		);
	}
	const responseHeaders = await copyResponseHeaders(response);
	const payload = await response.arrayBuffer();
	return new Response(response.status === 204 || response.status === 304 ? null : payload, {
		status: response.status,
		headers: responseHeaders
	});
}

export const GET = proxy;
export const POST = proxy;
export const PATCH = proxy;
export const DELETE = proxy;
