import { readFileSync, readdirSync } from 'node:fs';
import { join, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

// The sales screens use the portal's own controls (design §3), like every other page.

const SRC = fileURLToPath(new URL('../..', import.meta.url));
const svelteFiles = (dir: string) =>
	(readdirSync(join(SRC, dir), { recursive: true }) as string[])
		.filter((f) => f.endsWith('.svelte'))
		.map((f) => ({ name: `${dir}/${f.split(sep).join('/')}`, text: readFileSync(join(SRC, dir, f), 'utf8') }));
const files = [...svelteFiles('lib/sales'), ...svelteFiles('routes/(app)/sales')];

describe('sales controls', () => {
	it('the_selects_that_act_on_a_choice_are_the_portal_select', () => {
		// A native select fires `change` on every arrow-key step: a status or a role would be set
		// one keystroke at a time (review P6).
		for (const name of ['lib/sales/people/StatusPicker.svelte', 'lib/sales/day/SalesTeam.svelte']) {
			const f = files.find((x) => x.name === name)!;
			expect(f, name).toBeDefined();
			expect(f.text, name).not.toMatch(/<select\b/);
		}
	});

	it('no_native_select_or_date_field_in_sales', () => {
		// The portal's Select and DatePicker, as on every other page (review P11).
		const raw = files
			.filter((f) => /<select\b|type="date"/.test(f.text))
			.map((f) => f.name);
		expect(raw).toEqual([]);
	});
});
