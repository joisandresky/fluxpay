import type { RequestHandler } from './$types';
import { apiBaseUrl, copyResponseHeaders } from '#lib/server/api.js';

export const GET: RequestHandler = async (event) => {
	const token = encodeURIComponent(event.params.token);
	let response: Response;
	try {
		response = await fetch(`${apiBaseUrl()}/checkout/${token}`, {
			headers: { accept: event.request.headers.get('accept') ?? 'text/html' },
			redirect: 'manual'
		});
	} catch {
		return new Response('FluxPay API is unavailable', { status: 503 });
	}
	const headers = await copyResponseHeaders(response);
	const body = await response.text();
	return new Response(body, { status: response.status, headers });
};
