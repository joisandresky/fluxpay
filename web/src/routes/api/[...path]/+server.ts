import type { RequestHandler } from './$types';
import { apiBaseUrl, copyResponseHeaders, forwardHeaders } from '#lib/server/api.js';

async function proxy(event: Parameters<RequestHandler>[0]): Promise<Response> {
	const path = event.params.path;
	const target = `${apiBaseUrl()}/api/${path}${event.url.search}`;
	const method = event.request.method;
	const headers = forwardHeaders(event.request);
	let body: ArrayBuffer | undefined;
	if (method !== 'GET' && method !== 'HEAD') {
		body = await event.request.arrayBuffer();
	}
	let response: Response;
	try {
		response = await fetch(target, {
			method,
			headers,
			body,
			redirect: 'manual'
		});
	} catch {
		return new Response(
			JSON.stringify({
				success: false,
				error: {
					code: 'API_UNAVAILABLE',
					message: 'FluxPay API is unavailable. Check that the API process is running.',
					request_id: null
				}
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
export const PUT = proxy;
