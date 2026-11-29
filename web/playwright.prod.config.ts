import { defineConfig, devices } from '@playwright/test';
import base from './playwright.config';

// Smoke tests against the PRODUCTION build (`npm run build`, served by `node build`), so the
// Content-Security-Policy and the hashed inline bootstrap are exercised exactly as deployed
// (the dev server sends no CSP). Run: `npm run build && npx playwright test -c playwright.prod.config.ts`.
const WEB = 'http://localhost:4173';
const apiServer = Array.isArray(base.webServer) ? base.webServer[0] : base.webServer;

export default defineConfig({
	...base,
	testMatch: /.*\.prod\.spec\.ts/,
	testIgnore: [],
	use: { baseURL: WEB, trace: 'retain-on-failure' },
	projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
	webServer: [
		{
			...apiServer!,
			env: { ...apiServer!.env, APP_ORIGIN: WEB }
		},
		{
			command: 'node build',
			url: `${WEB}/sign-in`,
			timeout: 60_000,
			reuseExistingServer: false,
			env: { ORIGIN: WEB, PORT: '4173', API_BASE_URL: 'http://127.0.0.1:8080' }
		}
	]
});
