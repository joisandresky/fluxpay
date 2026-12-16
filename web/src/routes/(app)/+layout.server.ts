import { redirect, error } from '@sveltejs/kit';
import type { LayoutServerLoad } from './$types';
import { apiBaseUrl } from '#lib/server/api.js';

export const load: LayoutServerLoad = async ({ request, cookies, url }) => {
	const cookieHeader = request.headers.get('cookie') ?? '';
	if (!cookieHeader.includes('fluxpay_session=')) {
		redirect(302, `/login?next=${encodeURIComponent(url.pathname + url.search)}`);
	}
	let response: Response;
	try {
		response = await fetch(`${apiBaseUrl()}/api/v1/me`, {
			headers: { cookie: cookieHeader, accept: 'application/json' }
		});
	} catch {
		error(503, 'FluxPay API is unavailable. Check that the API process is running.');
	}
	if (response.status === 401) {
		redirect(302, `/login?next=${encodeURIComponent(url.pathname + url.search)}`);
	}
	if (!response.ok) {
		error(response.status === 503 ? 503 : 500, 'Could not load the merchant session.');
	}
	const body = (await response.json()) as {
		data: {
			id: string;
			email: string;
			created_at: string;
			memberships: { merchant_id: string; merchant_name: string; role: string }[];
		};
	};
	const me = body.data;
	const memberships = me.memberships ?? [];
	if (memberships.length === 0) {
		if (url.pathname !== '/onboarding') redirect(302, '/onboarding');
		return { me, memberships, activeMerchant: null, role: null };
	}
	if (url.pathname === '/onboarding') redirect(302, '/dashboard');
	const cookieMerchant = cookies.get('fp_merchant');
	const active =
		memberships.find((membership) => membership.merchant_id === cookieMerchant) ?? memberships[0];
	if (cookieMerchant !== active.merchant_id) {
		cookies.set('fp_merchant', active.merchant_id, {
			path: '/',
			httpOnly: false,
			sameSite: 'lax',
			maxAge: 60 * 60 * 24 * 30
		});
	}
	return { me, memberships, activeMerchant: active, role: active.role };
};
