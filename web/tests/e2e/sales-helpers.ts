/**
 * Sales CRM browser-test helpers (contract C6). Frozen after Wave 0.
 *
 * `salesFixture` adds the sales world (a lead, two reps, two lists, six companies, twenty people)
 * to the studio `/api/test/seed` made; call the seed first.
 */
import { expect, type APIRequestContext, type Browser, type BrowserContext, type Page } from '@playwright/test';
import { API, WEB } from './stack';

import { signInAs as signIn } from './review-helpers';

/** Signed in as `email`. Call asks first outside 9:00 to 19:00 in the lead's time, so a run at
 *  night in India answers "Call anyway" wherever that question appears. */
export async function signInAs(page: Page, email: string): Promise<void> {
	const anyway = page.getByTestId('call-anyway');
	await page.addLocatorHandler(anyway, async () => {
		await anyway.click();
	});
	await signIn(page, email);
}

export interface SalesFixture {
	studio_id: string;
	lead: { id: string; email: string };
	rep_a: { id: string; email: string };
	rep_b: { id: string; email: string };
	lists: { hot: string; cold: string };
	companies: { id: string; name: string; owner_id: string | null }[];
	people: {
		id: string;
		name: string;
		company_id: string;
		owner_id: string | null;
		phone: string;
		list_id: string;
	}[];
	/** With `{ unknown_caller: true }`: the unassigned lead a missed call from an unknown number
	 *  makes (no company), the one kind of unassigned person a rep sees in the Inbox. */
	unknown_caller: { id: string; name: string; phone: string } | null;
}

export async function salesFixture(request: APIRequestContext, body: Record<string, unknown> = {}): Promise<SalesFixture> {
	const res = await request.post(`${API}/api/dev/sales/fixture`, { data: body });
	expect(res.status(), await res.text()).toBe(200);
	return (await res.json()) as SalesFixture;
}

const LOCAL_HOSTS = new Set(['localhost', '127.0.0.1', '[::1]']);
const offMachine = (url: URL) => !LOCAL_HOSTS.has(url.hostname);

/**
 * The sales specs never reach a live provider (Google, Exotel, Meta) or any other host: every
 * request and web socket that leaves this machine is refused before it goes. Call it on every
 * browser context a sales spec uses (`localContext` does it for a new one).
 */
export async function localOnly(context: BrowserContext) {
	await context.route(offMachine, (route) => route.abort('blockedbyclient'));
	await context.routeWebSocket(offMachine, (ws) => ws.close());
}

/** A second browser (another person signed in) on this worker's web server, local only. */
export async function localContext(browser: Browser): Promise<BrowserContext> {
	const context = await browser.newContext({ baseURL: WEB });
	await localOnly(context);
	return context;
}
