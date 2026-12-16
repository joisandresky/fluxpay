import { fail, redirect } from '@sveltejs/kit';
import type { Actions, PageServerLoad } from './$types';
import { apiBaseUrl } from '#lib/server/api.js';
import {
	decryptOperatorCookie,
	encryptOperatorCookie,
	operatorCookieName,
	operatorCookieOptions
} from '#lib/server/operator-session.js';

export const load: PageServerLoad = async ({ cookies, url }) => {
	const raw = cookies.get(operatorCookieName());
	if (raw && decryptOperatorCookie(raw)) {
		redirect(302, url.searchParams.get('next') || '/ops/providers');
	}
	return {};
};

export const actions: Actions = {
	login: async ({ request, cookies, url }) => {
		const form = await request.formData();
		const token = String(form.get('token') ?? '').trim();
		if (!token) return fail(400, { error: 'Enter the operator token.' });
		let response: Response;
		try {
			response = await fetch(`${apiBaseUrl()}/api/v1/ops/providers`, {
				headers: { authorization: `Bearer ${token}`, accept: 'application/json' }
			});
		} catch {
			return fail(503, { error: 'FluxPay API is unavailable. Check that the API process is running.' });
		}
		if (response.status === 401 || response.status === 403) {
			return fail(401, { error: 'Invalid operator token.' });
		}
		if (!response.ok) {
			return fail(503, { error: 'Operator authentication is unavailable.' });
		}
		cookies.set(operatorCookieName(), encryptOperatorCookie(token), operatorCookieOptions());
		redirect(303, url.searchParams.get('next') || '/ops/providers');
	},
	logout: async ({ cookies }) => {
		cookies.delete(operatorCookieName(), { path: '/' });
		redirect(303, '/ops/login');
	}
};
