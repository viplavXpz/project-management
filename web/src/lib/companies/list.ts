/** Reading `GET /api/companies`: a page at a time, every page followed. */
import { api } from '$lib/api/client';
import type { components } from '$lib/api/schema';

export type CompanyItem = components['schemas']['CompanyItem'];

/** The most pages read (200 each): a studio has hundreds of companies, not thousands. */
const MAX_PAGES = 25;

/**
 * Every company the caller may see, for a list or a picker (`stage` limits it to prospects or
 * clients). Pass the request's `cookie` when rendering on the server. Returns null when the first
 * page failed; a later page that fails ends the list there.
 */
export async function listCompanies(fetchFn: typeof fetch, options: { stage?: 'prospect' | 'client'; cookie?: string | null } = {}): Promise<CompanyItem[] | null> {
	const out: CompanyItem[] = [];
	let cursor: string | null = null;
	for (let i = 0; i < MAX_PAGES; i++) {
		const q = new URLSearchParams({ limit: '200' });
		if (options.stage) q.set('stage', options.stage);
		if (cursor) q.set('cursor', cursor);
		const res = await api(fetchFn, `/api/companies?${q}`, { cookie: options.cookie });
		if (!res.ok) return i === 0 ? null : out;
		const page = (await res.json()) as { items: CompanyItem[]; next_cursor?: string | null };
		out.push(...page.items);
		cursor = page.next_cursor ?? null;
		if (!cursor) break;
	}
	return out;
}

/** The label in the New project client list: a prospect says so. */
export const companyLabel = (c: Pick<CompanyItem, 'name' | 'client_since'>): string => (c.client_since ? c.name : `${c.name} (prospect)`);

/**
 * The company a typed or picked text means: the exact label ("Acme (prospect)") first, else the
 * name in any letter case, a client before a prospect of the same name.
 */
export function matchCompany<C extends Pick<CompanyItem, 'name' | 'client_since'>>(companies: C[], typed: string): C | undefined {
	const t = typed.trim().toLowerCase();
	if (!t) return undefined;
	return (
		companies.find((c) => companyLabel(c).toLowerCase() === t && !c.client_since) ??
		companies.find((c) => c.name.trim().toLowerCase() === t && !!c.client_since) ??
		companies.find((c) => c.name.trim().toLowerCase() === t)
	);
}
