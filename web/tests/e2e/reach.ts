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
