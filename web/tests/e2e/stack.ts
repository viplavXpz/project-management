// The servers this Playwright worker talks to. Each parallel worker gets its own API, web dev
// server and database (playwright.config.ts starts them), because a test's seed wipes the
// database it uses. Worker 0 keeps the classic addresses (API :8080, web :5173).
//
// Playwright sets TEST_PARALLEL_INDEX in every worker process before the specs load; it is unset
// in the runner process that reads the config.
//
// Worker n > 0 uses API :8090 + n (8081 belongs to the production smoke tests,
// playwright.prod.config.ts) and web :5173 + n.
//
// E2E_PORT_OFFSET (default 0) shifts every one of these ports, so several checkouts can run their
// browser suites at once (each with its own E2E_DB_PORT): one checkout 0, another 200, a third
// 400. The Garage bucket's CORS (scripts/dev-storage.ps1, storage::dev_app_origins) allows web
// ports 5173-5176 and 4173 at offsets 0, 200 and 400, so up to 4 workers per checkout can upload
// media.

export const PORT_OFFSET = Number(process.env.E2E_PORT_OFFSET ?? 0);
if (!Number.isInteger(PORT_OFFSET) || PORT_OFFSET < 0) {
	throw new Error(`E2E_PORT_OFFSET must be a whole number >= 0, not ${process.env.E2E_PORT_OFFSET}`);
}

export const apiPort = (n: number) => (n === 0 ? 8080 : 8090 + n) + PORT_OFFSET;
export const webPort = (n: number) => 5173 + n + PORT_OFFSET;
// The production smoke tests' servers (playwright.prod.config.ts).
export const PROD_API_PORT = 8081 + PORT_OFFSET;
export const PROD_WEB_PORT = 4173 + PORT_OFFSET;

export const WORKER = Number(process.env.TEST_PARALLEL_INDEX ?? 0);
export const API = `http://127.0.0.1:${apiPort(WORKER)}`;
export const WEB = `http://localhost:${webPort(WORKER)}`;
export const PROD_API = `http://127.0.0.1:${PROD_API_PORT}`;
export const PROD_WEB = `http://localhost:${PROD_WEB_PORT}`;
