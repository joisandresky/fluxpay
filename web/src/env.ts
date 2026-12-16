import { defineEnvVars } from '@sveltejs/kit/env';

export const variables = defineEnvVars({
	API_BASE_URL: {
		schema: (value) => (value && value.trim() ? value.trim() : 'http://127.0.0.1:8080'),
		description: 'FluxPay Rust API base URL used by the SvelteKit server proxy.'
	},
	WEB_SESSION_SECRET: {
		schema: (value) => (value && value.trim() ? value.trim() : 'local-sandbox-operator-session-secret-change-me'),
		description: 'Server-side secret used to encrypt the operator console session cookie.'
	},
	APP_ENV: {
		schema: (value) => (value && value.trim() ? value.trim() : 'local'),
		description: 'Application environment; production enables secure cookies.'
	}
});
