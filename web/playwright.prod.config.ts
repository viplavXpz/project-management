import { defineConfig, devices } from '@playwright/test';
import base from './playwright.config';
import { PROD_API, PROD_API_PORT, PROD_WEB, PROD_WEB_PORT } from './tests/e2e/stack';

// Tests against the PRODUCTION build (`npm run build`, then `vite preview`, which runs the built
// server with the same hooks and Content-Security-Policy as `node build` and adds the `/api`
// proxy that Caddy provides when deployed), so the CSP and the hashed inline bootstrap are
// exercised exactly as deployed (the dev server sends no CSP).
// Run: `npx playwright test -c playwright.prod.config.ts` (it builds first).
//
// Its own ports (web 4173, API 8081, both + E2E_PORT_OFFSET), so it never reuses a dev server or
// the default test API. The API stores media in the local Garage container
// (`scripts/dev-storage.ps1`, bucket xperienz-dev, whose CORS allows http://localhost:4173), and
// the web server gets that origin as STORAGE_ORIGINS, as the deployed web container does (D22).
const WEB = PROD_WEB;
const API = PROD_API;
const STORAGE_ORIGIN = 'http://localhost:3900';
const apiServer = Array.isArray(base.webServer) ? base.webServer[0] : base.webServer;

export default defineConfig({
	...base,
	testMatch: /.*\.prod\.spec\.ts/,
	testIgnore: [],
	// One API and one database serve every production test, and each test's seed wipes it: run them
	// one at a time (the base config's parallel workers each have their own, this one has a single set).
	workers: 1,
	fullyParallel: false,
	use: { baseURL: WEB, trace: 'retain-on-failure' },
	// Branded Chrome (D28): Playwright's bundled Chromium cannot decode H.264 proxies.
	projects: [{ name: 'chrome', use: { ...devices['Desktop Chrome'], channel: 'chrome' } }],
	webServer: [
		{
			...apiServer!,
			url: `${API}/api/health`,
			reuseExistingServer: false,
			env: {
				...apiServer!.env,
				APP_ORIGIN: WEB,
				BIND_ADDR: `127.0.0.1:${PROD_API_PORT}`,
				STORAGE_PROVIDER: 's3',
				STORAGE_ENDPOINT: STORAGE_ORIGIN,
				STORAGE_PUBLIC_ENDPOINT: STORAGE_ORIGIN,
				STORAGE_REGION: 'garage',
				STORAGE_BUCKET: 'xperienz-dev',
				// The dev-only Garage key from .env.example (never a real credential).
				STORAGE_ACCESS_KEY_ID: 'GK0000000000000000000000de',
				STORAGE_SECRET_ACCESS_KEY:
					'dededededededededededededededededededededededededededededededede',
				STORAGE_PATH_STYLE: 'true'
			}
		},
		{
			command: `npm run build && npx vite preview --port ${PROD_WEB_PORT} --strictPort`,
			url: `${WEB}/sign-in`,
			timeout: 300_000,
			reuseExistingServer: false,
			env: {
				NODE_ENV: 'production',
				ORIGIN: WEB,
				API_BASE_URL: API,
				STORAGE_ORIGINS: STORAGE_ORIGIN,
				// The local Garage is plain http; production refuses http storage without this.
				CSP_ALLOW_HTTP_STORAGE: '1',
				// The UI kit showcase (/dev/ui-kit) is reachable, so the floating widgets run under the CSP.
				PUBLIC_TEST_HARNESS: '1'
			}
		}
	]
});
