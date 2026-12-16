import { redirect } from '@sveltejs/kit';
import type { LayoutServerLoad } from './$types';
import { decryptOperatorCookie, operatorCookieName } from '#lib/server/operator-session.js';

export const load: LayoutServerLoad = async ({ cookies, url }) => {
	const raw = cookies.get(operatorCookieName());
	const token = raw ? decryptOperatorCookie(raw) : null;
	if (!token) {
		redirect(302, `/ops/login?next=${encodeURIComponent(url.pathname + url.search)}`);
	}
	return { operator: true };
};
