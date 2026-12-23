import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

// The phone, the call card, the call-back reminders and the wrap-up live across the whole signed-in
// app for people in sales, not only inside /sales (design §8.1, §7.3; review P7).

const read = (path: string) => readFileSync(fileURLToPath(new URL(path, import.meta.url)), 'utf8');
const app = read('../../routes/(app)/+layout.svelte');
const sales = read('../../routes/(app)/sales/+layout.svelte');
const PARTS = ['PhoneDock', 'Reminders', 'NeedsEmailCard', 'WrapUpHost'];

describe('the sales pieces that live across pages', () => {
	it('are_mounted_in_the_signed_in_layout_for_people_in_sales_only', () => {
		const gate = app.match(/\{#if usesSales\(data\.me\)\}([\s\S]*?)\{\/if\}/);
		expect(gate, 'a block behind usesSales(data.me)').not.toBeNull();
		for (const part of PARTS) expect(gate![1], part).toContain(`<${part} />`);
	});

	it('are_not_mounted_again_in_the_sales_layout', () => {
		for (const part of PARTS) expect(sales, part).not.toContain(`<${part}`);
	});
});
