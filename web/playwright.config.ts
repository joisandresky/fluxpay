import { defineConfig } from '@playwright/test';

export default defineConfig({
	workers: 1,
	timeout: 45_000,
	expect: { timeout: 10_000 },
	use: {
		baseURL: 'http://127.0.0.1:4173',
		trace: 'retain-on-failure'
	},
	webServer: [
		{
			command: 'node tests/mock-api.mjs',
			url: 'http://127.0.0.1:18080/api/v1/me',
			reuseExistingServer: false,
			timeout: 30_000,
			env: { MOCK_PORT: '18080', MOCK_OPERATOR_TOKEN: 'operator-test-token-32chars' }
		},
		{
			command:
				'npm run build && API_BASE_URL=http://127.0.0.1:18080 WEB_SESSION_SECRET=playwright-session-secret APP_ENV=local npm run preview -- --host 127.0.0.1 --port 4173',
			url: 'http://127.0.0.1:4173/login',
			reuseExistingServer: false,
			timeout: 120_000,
			env: {
				API_BASE_URL: 'http://127.0.0.1:18080',
				WEB_SESSION_SECRET: 'playwright-session-secret',
				APP_ENV: 'local'
			}
		}
	],
	testMatch: 'tests/*.spec.ts',
	testIgnore: 'tests/real-stack.spec.ts'
});
