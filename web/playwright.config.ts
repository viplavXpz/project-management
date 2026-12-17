import { defineConfig, devices, type PlaywrightTestConfig } from '@playwright/test';
import { apiPort, webPort } from './tests/e2e/stack';

// Browser tests run against the real API (built with the `test-endpoints` feature, capture
// mailbox, fake WhatsApp) and the real SvelteKit dev server.
//
// They run in parallel: each Playwright worker gets its own API (worker 0 :8080, worker n :8090 + n;
// 8081 is the production smoke tests'), web dev server (:5173 + n) and database, because every test's seed wipes the database it uses. Worker 0 keeps
// the classic addresses and the `xperienz` database; worker n uses `xperienz_e2e_<n>`, created on
// first use. E2E_WORKERS sets the count (default 3; 1 with E2E_WORKER, whose media worker reads
// one database). E2E_DB_PORT picks the Postgres (default the dev one on 5544; a
// `scripts/test-db.ps1` container is faster). The Garage bucket CORS allows web ports 5173-5176
// (`scripts/dev-storage.ps1`), so up to 4 workers can upload media.
// E2E_PORT_OFFSET (default 0; tests/e2e/stack.ts) shifts every API and web port, so several
// checkouts can run their suites at once: give each its own offset (0, 200 or 400, which the
// Garage CORS allows) and its own E2E_DB_PORT.
type ServerList = Extract<PlaywrightTestConfig['webServer'], unknown[]>;
const WORKERS = Number(process.env.E2E_WORKERS ?? (process.env.E2E_WORKER ? 1 : 3));
const DB_PORT = process.env.E2E_DB_PORT ?? '5544';
const dbUrl = (user: string, password: string, n: number) =>
	`postgres://${user}:${password}@127.0.0.1:${DB_PORT}/${n === 0 ? 'xperienz' : `xperienz_e2e_${n}`}`;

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
	// Tests (not just files) are spread over the workers: every test seeds its own data.
	fullyParallel: true,
	workers: WORKERS,
	retries: 0,
	// E2E_SUBSET=ci runs only the tests titled with @ci (the pull-request run; the full suite runs on
	// main and nightly).
	grep: process.env.E2E_SUBSET === 'ci' ? /@ci/ : undefined,
	timeout: 60_000,
	expect: { timeout: 10_000 },
	reporter: [['list']],
	// Each spec sets its worker's baseURL with `test.use({ baseURL: WEB })` (tests/e2e/stack.ts).
	use: { trace: 'retain-on-failure' },
	projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
	webServer: Array.from({ length: WORKERS }, (_, n): ServerList => {
		const api = `http://127.0.0.1:${apiPort(n)}`;
		const web = `http://localhost:${webPort(n)}`;
		return [
			{
				// Create (worker n > 0) and migrate this worker's database, then serve the API with
				// the test-only endpoints.
				command:
					'cargo run -q -p api --bin migrate && cargo run -q -p api --features test-endpoints --bin api',
				cwd: '..',
				url: `${api}/api/health`,
				timeout: 600_000,
				reuseExistingServer: !process.env.CI,
				env: {
					APP_DATABASE_URL: dbUrl('xp_app', 'xp_app_dev', n),
					MIGRATOR_DATABASE_URL: dbUrl('xp_migrator', 'xp_migrator_dev', n),
					// Plan 7: POST /api/test/notify/drain runs the notification engine as xp_notifier.
					NOTIFIER_DATABASE_URL: dbUrl('xp_notifier', 'xp_notifier_dev', n),
					MIGRATE_CREATE_DATABASE: '1',
					APP_ORIGIN: web,
					OTP_HMAC_SECRET: 'e2e-only-otp-hmac-secret-0123456789abcdef',
					// One-click unsubscribe links (gate S-4: not the sign-in secret).
					NOTIFY_UNSUBSCRIBE_SECRET: 'e2e-only-unsubscribe-secret-0123456789abcdef',
					// A share goes at once; a spec about the wait asks for one (POST /api/test/share-hold).
					SHARE_HOLD_SECONDS: '0',
					EMAIL_PROVIDER: 'capture',
					GOOGLE_WORKSPACE_DOMAIN: 'xperie.nz,xplorazzi.com',
					WHATSAPP_PROVIDER: 'fake',
					// Plan 7: sending is live in the browser suite (the drain sends both channels through
					// the capture mailbox and the fake WhatsApp), so the pages say so and the studio
					// note offers "Also send to the client" (Plan 6; derived from these two).
					NOTIFY_EMAIL: 'on',
					NOTIFY_WHATSAPP: 'on',
					// Sales CRM: the WhatsApp webhook spec signs its bodies with this secret, and Google
					// connect, mail and meetings run on the fakes (test-endpoints builds only).
					WHATSAPP_APP_SECRET: 'e2e-only-meta-app-secret-0123456789abcdef',
					SALES_GOOGLE_FAKE: '1',
					// Apollo is never set up here, whatever key the shell that starts the suite holds:
					// the suite never calls Apollo or spends its credits, and sales-apollo-fetch.spec.ts
					// checks the "not set up" path. Blank, not empty: an empty value may not survive
					// Windows' environment block; the API trims a blank key to none.
					APOLLO_API_KEY: ' ',
					...storageEnv,
					BIND_ADDR: `127.0.0.1:${apiPort(n)}`,
					RUST_LOG: 'warn',
					// The shared dev Postgres can be slow while other test runs create databases.
					REQUEST_TIMEOUT_SECS: '120'
				}
			},
			{
				// Worker 0 also copies the vendored 3D transcoder (as `npm run dev` does); the others skip
				// it so the copies never race (tests start once every server is up). `--bypass-lock` lets
				// several Vite dev servers run for one project, which Vite refuses by default.
				command: `${n === 0 ? 'node scripts/copy-vendor.mjs && ' : ''}npx vite dev --port ${webPort(n)} --strictPort --bypass-lock`,
				url: `${web}/@vite/client`,
				timeout: 120_000,
				reuseExistingServer: !process.env.CI,
				// PUBLIC_TEST_HARNESS serves the players' test page /dev/media-harness (Task 17).
				env: { API_BASE_URL: api, PUBLIC_TEST_HARNESS: '1' }
			}
		];
	}).flat()
});