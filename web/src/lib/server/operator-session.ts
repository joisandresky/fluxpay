import { APP_ENV, WEB_SESSION_SECRET } from '$app/env/private';
import { createCipheriv, createDecipheriv, createHash, randomBytes } from 'node:crypto';

const COOKIE_NAME = 'fp_operator';
const MAX_AGE = 60 * 60 * 8;

function key(): Buffer {
	const secret = WEB_SESSION_SECRET;
	return createHash('sha256').update(secret).digest();
}

export function encryptOperatorCookie(token: string): string {
	const iv = randomBytes(12);
	const cipher = createCipheriv('aes-256-gcm', key(), iv);
	const encrypted = Buffer.concat([cipher.update(token, 'utf8'), cipher.final()]);
	const tag = cipher.getAuthTag();
	return Buffer.concat([iv, tag, encrypted]).toString('base64url');
}

export function decryptOperatorCookie(value: string): string | null {
	try {
		const raw = Buffer.from(value, 'base64url');
		const iv = raw.subarray(0, 12);
		const tag = raw.subarray(12, 28);
		const data = raw.subarray(28);
		const decipher = createDecipheriv('aes-256-gcm', key(), iv);
		decipher.setAuthTag(tag);
		return Buffer.concat([decipher.update(data), decipher.final()]).toString('utf8');
	} catch {
		return null;
	}
}

export function operatorCookieName(): string {
	return COOKIE_NAME;
}

export function operatorCookieOptions() {
	return {
		path: '/',
		httpOnly: true,
		sameSite: 'lax' as const,
		secure: APP_ENV === 'production',
		maxAge: MAX_AGE
	};
}
