import { defineConfig, devices } from '@playwright/test';

// Browser tests run against the real API (built with the `test-endpoints` feature, capture
// mailbox, fake WhatsApp) on the project-local dev Postgres, and the real SvelteKit dev server.
const API = 'http://127.0.0.1:8080';
const WEB = 'http://localhost:5173';
const DB = 'postgres://%s:%s@127.0.0.1:5544/xperienz';

export default defineConfig({
	testDir: 'tests/e2e',
	// Production-build smoke tests run with playwright.prod.config.ts only.
	testIgnore: /.*\.prod\.spec\.ts/,
	fullyParallel: false,
	workers: 1,
	retries: 0,
	timeout: 60_000,
	expect: { timeout: 10_000 },
	reporter: [['list']],
	use: { baseURL: WEB, trace: 'retain-on-failure' },
	projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
	webServer: [
		{
			// Migrate, then serve the API with the test-only endpoints.
			command:
				'cargo run -q -p api --bin migrate && cargo run -q -p api --features test-endpoints --bin api',
			cwd: '..',
			url: `${API}/api/health`,
			timeout: 600_000,
			reuseExistingServer: !process.env.CI,
			env: {
				APP_DATABASE_URL: DB.replace('%s', 'xp_app').replace('%s', 'xp_app_dev'),
				MIGRATOR_DATABASE_URL: DB.replace('%s', 'xp_migrator').replace('%s', 'xp_migrator_dev'),
				APP_ORIGIN: WEB,
				OTP_HMAC_SECRET: 'e2e-only-otp-hmac-secret-0123456789abcdef',
				EMAIL_PROVIDER: 'capture',
				GOOGLE_WORKSPACE_DOMAIN: 'xperie.nz,xplorazzi.com',
				WHATSAPP_PROVIDER: 'fake',
				// No media flows yet: the in-memory store (local origins only). The media suites
				// switch this to the Garage container.
				STORAGE_PROVIDER: 'memory',
				BIND_ADDR: '127.0.0.1:8080',
				RUST_LOG: 'warn',
				// The shared dev Postgres can be slow while other test runs create databases.
				REQUEST_TIMEOUT_SECS: '120'
			}
		},
		{
			command: 'npm run dev',
			url: `${WEB}/@vite/client`,
			timeout: 120_000,
			reuseExistingServer: !process.env.CI,
			// PUBLIC_TEST_HARNESS serves the players' test page /dev/media-harness (Task 17).
			env: { API_BASE_URL: API, PUBLIC_TEST_HARNESS: '1' }
		}
	]
});
