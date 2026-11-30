import { defineConfig, devices } from '@playwright/test';

// Browser tests run against the real API (built with the `test-endpoints` feature, capture
// mailbox, fake WhatsApp) on the project-local dev Postgres, and the real SvelteKit dev server.
const API = 'http://127.0.0.1:8080';
const WEB = 'http://localhost:5173';
const DB = 'postgres://%s:%s@127.0.0.1:5544/xperienz';

// Media is stored in the local Garage container (`powershell -File scripts/dev-storage.ps1`,
// bucket xperienz-dev, whose CORS allows http://localhost:5173), so the media specs upload and
// play for real. `E2E_STORAGE=memory` runs the suite on the in-memory store instead (the media
// specs that need real storage then skip). The specs read E2E_STORAGE themselves.
// `failed_file_shows_reason_and_reprocess` also needs the media worker on the general pool:
//   docker compose -f deploy/docker-compose.dev.yml --profile worker up -d --no-deps worker-dev
// then run with E2E_WORKER=1 (without it that one test skips).
process.env.E2E_STORAGE ??= 'garage';
const garage = process.env.E2E_STORAGE === 'garage';
const STORAGE_ORIGIN = 'http://localhost:3900';
const storageEnv: Record<string, string> = garage
	? {
			STORAGE_PROVIDER: 's3',
			STORAGE_ENDPOINT: STORAGE_ORIGIN,
			STORAGE_PUBLIC_ENDPOINT: STORAGE_ORIGIN,
			STORAGE_REGION: 'garage',
			STORAGE_BUCKET: 'xperienz-dev',
			// The dev-only Garage key from .env.example (never a real credential).
			STORAGE_ACCESS_KEY_ID: 'GK0000000000000000000000de',
			STORAGE_SECRET_ACCESS_KEY: 'dededededededededededededededededededededededededededededededede',
			STORAGE_PATH_STYLE: 'true'
		}
	: { STORAGE_PROVIDER: 'memory' };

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
				...storageEnv,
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
