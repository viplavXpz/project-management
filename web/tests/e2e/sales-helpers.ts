/**
 * Sales CRM browser-test helpers (contract C6). Frozen after Wave 0.
 *
 * `salesFixture` adds the sales world (a lead, two reps, two lists, six companies, twenty people)
 * to the studio `/api/test/seed` made; call the seed first.
 */
import { expect, type APIRequestContext } from '@playwright/test';
import { API } from './stack';

export { signInAs } from './review-helpers';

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
}

export async function salesFixture(request: APIRequestContext, body: Record<string, unknown> = {}): Promise<SalesFixture> {
	const res = await request.post(`${API}/api/dev/sales/fixture`, { data: body });
	expect(res.status(), await res.text()).toBe(200);
	return (await res.json()) as SalesFixture;
}
