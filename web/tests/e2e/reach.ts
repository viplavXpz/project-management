import type { Locator } from '@playwright/test';

/** A tap anywhere along the middle of `l` (start, centre, end) lands on `l` itself. */
export async function reachable(l: Locator): Promise<boolean> {
	return l.evaluate((el) => {
		const r = el.getBoundingClientRect();
		const y = r.top + r.height / 2;
		return [r.left + Math.min(12, r.width / 2), r.left + r.width / 2, r.right - Math.min(12, r.width / 2)].every((x) => {
			const hit = document.elementFromPoint(x, y);
			return !!hit && (hit === el || el.contains(hit));
		});
	});
}

/** What a tap along the middle of `l` lands on instead, for a failure's message: "" when `l`
 *  is reachable, else where `l` is and the element hit (its tag, test id and class). */
export async function coveredBy(l: Locator): Promise<string> {
	return l.evaluate((el) => {
		const r = el.getBoundingClientRect();
		const y = r.top + r.height / 2;
		const name = (e: Element | null) =>
			e ? `${e.tagName.toLowerCase()}${e.getAttribute('data-testid') ? `[${e.getAttribute('data-testid')}]` : ''}.${String(e.getAttribute('class') ?? '').split(/\s+/).slice(0, 2).join('.')}` : 'nothing';
		const misses = [r.left + Math.min(12, r.width / 2), r.left + r.width / 2, r.right - Math.min(12, r.width / 2)]
			.map((x) => document.elementFromPoint(x, y))
			.filter((hit) => !(hit && (hit === el || el.contains(hit))));
		if (!misses.length) return '';
		const holder = misses[0]?.closest('[data-testid]');
		return `at y ${Math.round(r.top)}-${Math.round(r.bottom)} of ${innerHeight}: under ${name(misses[0])} in ${name(holder ?? null)}`;
	});
}
