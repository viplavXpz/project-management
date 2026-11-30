// The servers this Playwright worker talks to. Each parallel worker gets its own API, web dev
// server and database (playwright.config.ts starts them), because a test's seed wipes the
// database it uses. Worker 0 keeps the classic addresses (API :8080, web :5173).
//
// Playwright sets TEST_PARALLEL_INDEX in every worker process before the specs load; it is unset
// in the runner process that reads the config.
//
// Worker n > 0 uses API :8090 + n (8081 belongs to the production smoke tests,
// playwright.prod.config.ts) and web :5173 + n (the Garage bucket CORS allows 5173-5176).

export const apiPort = (n: number) => (n === 0 ? 8080 : 8090 + n);
export const webPort = (n: number) => 5173 + n;

export const WORKER = Number(process.env.TEST_PARALLEL_INDEX ?? 0);
export const API = `http://127.0.0.1:${apiPort(WORKER)}`;
export const WEB = `http://localhost:${webPort(WORKER)}`;
