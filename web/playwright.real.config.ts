import { defineConfig } from '@playwright/test';

export default defineConfig({
	workers: 1,
	timeout: 60_000,
	expect: { timeout: 15_000 },
	use: {
		baseURL: process.env.REAL_STACK_URL ?? 'http://localhost:5173',
		trace: 'retain-on-failure'
	},
	testMatch: 'tests/real-stack.spec.ts'
});
