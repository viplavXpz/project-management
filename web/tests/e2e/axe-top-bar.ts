/**
 * The top bar stays on screen while the page scrolls (sticky). A target that has scrolled up
 * beneath it is then "partly obscured" by the bar's links to axe's target-size rule: that is the
 * bar doing its job, not a target too small. This drops exactly those findings, and keeps every
 * other target-size finding (a target obscured by anything else, or too small on its own).
 */
import type { Page } from '@playwright/test';
import type { Result } from 'axe-core';

export async function withoutTopBarOverlap(page: Page, violations: Result[]): Promise<Result[]> {
	const out: Result[] = [];
	for (const v of violations) {
		if (v.id !== 'target-size') {
			out.push(v);
			continue;
		}
		const nodes = [];
		for (const node of v.nodes) {
			const related = [...node.any, ...node.all, ...node.none].flatMap((c) => c.relatedNodes ?? []);
			const selectors = related.map((r) => r.target.join(' '));
			const onlyTheBar =
				selectors.length > 0 &&
				(await page.evaluate(
					(sels) => sels.every((s) => !!document.querySelector(s)?.closest('[data-testid="top-bar"]')),
					selectors
				));
			const self = node.target.join(' ');
			const selfInBar = await page.evaluate((s) => !!document.querySelector(s)?.closest('[data-testid="top-bar"]'), self);
			if (!onlyTheBar && !selfInBar) nodes.push(node);
		}
		if (nodes.length > 0) out.push({ ...v, nodes });
	}
	return out;
}
