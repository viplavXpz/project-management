import { readFileSync, readdirSync } from 'node:fs';
import { join, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { contrast } from '../schedule/colour';

// The look's rules that neither axe nor the compiler checks (ux-review/system.md 3.2, 3.3, 3.6).

const SRC = fileURLToPath(new URL('../..', import.meta.url));
const files = (readdirSync(SRC, { recursive: true }) as string[])
	.filter((f) => /\.(svelte|css|ts|html)$/.test(f) && !f.endsWith('.test.ts') && !f.endsWith('schema.d.ts'))
	.map((f) => ({ name: f.split(sep).join('/'), text: readFileSync(join(SRC, f), 'utf8') }));
const tokens = files.find((f) => f.name === 'lib/theme/tokens.css')!.text;

function token(name: string): string {
	const m = tokens.match(new RegExp(`--${name}: (#[0-9a-f]{6})`));
	expect(m, `--${name}`).not.toBeNull();
	return m![1];
}

describe('theme', () => {
	it('every_var_used_is_defined_somewhere', () => {
		const defined = new Set<string>();
		for (const f of files) {
			// In CSS (`--x:`), a Svelte style directive (`style:--x`), or setProperty('--x').
			for (const m of f.text.matchAll(/(?:^|[\s{;"'`])(--[a-z0-9-]+)\s*:|style:(--[a-z0-9-]+)|setProperty\(\s*['"](--[a-z0-9-]+)/gm)) {
				defined.add(m[1] ?? m[2] ?? m[3]);
			}
		}
		const missing: string[] = [];
		for (const f of files) {
			for (const m of f.text.matchAll(/var\(\s*(--[a-z0-9-]+)/g)) {
				// Set by Bits UI on its own elements.
				if (!defined.has(m[1]) && !m[1].startsWith('--bits-')) missing.push(`${f.name}: ${m[1]}`);
			}
		}
		expect(missing).toEqual([]);
	});

	it('orange_is_only_the_main_button', () => {
		const uses = files
			.filter((f) => f.name !== 'lib/theme/tokens.css')
			.filter((f) => /var\(--(accent|on-accent)|#e26f26|226, ?111, ?38/i.test(f.text))
			.map((f) => f.name);
		expect(uses).toEqual([]);
		// In tokens.css: the main button's three states.
		expect(tokens.match(/var\(--accent[a-z-]*\)/g)).toEqual([
			'var(--accent)',
			'var(--accent-hover)',
			'var(--accent-press)'
		]);
	});

	it('edges_and_focus_are_at_least_3_to_1_and_text_4_5_to_1_on_every_surface', () => {
		for (const surface of ['bg', 'surface-1', 'surface-2', 'surface-3', 'stage']) {
			for (const edge of ['control-line', 'focus']) {
				expect(contrast(token(edge), token(surface)), `${edge} on ${surface}`).toBeGreaterThanOrEqual(3);
			}
			for (const text of ['text-strong', 'text', 'text-2', 'success', 'warning', 'danger', 'client']) {
				expect(contrast(token(text), token(surface)), `${text} on ${surface}`).toBeGreaterThanOrEqual(4.5);
			}
		}
		for (const fill of ['accent', 'accent-hover', 'accent-press', 'danger']) {
			expect(contrast(token('on-accent'), token(fill)), `label on ${fill}`).toBeGreaterThanOrEqual(4.5);
		}
		expect(contrast(token('focus'), token('accent'))).toBeGreaterThanOrEqual(3);
	});

	it('greys_are_neutral', () => {
		for (const name of ['bg', 'surface-1', 'surface-2', 'surface-3', 'stage', 'border', 'control-line', 'text-strong', 'text', 'text-2']) {
			const hex = token(name);
			expect([hex.slice(3, 5), hex.slice(5, 7)], name).toEqual([hex.slice(1, 3), hex.slice(1, 3)]);
		}
	});

	it('no_text_is_smaller_than_12px', () => {
		const small: string[] = [];
		for (const f of files) {
			for (const m of f.text.matchAll(/font-size:\s*([\d.]+)(px|rem)/g)) {
				if (Number(m[1]) * (m[2] === 'rem' ? 16 : 1) < 12) small.push(`${f.name}: ${m[0]}`);
			}
		}
		expect(small).toEqual([]);
	});

	it('the_input_look_has_its_own_name_so_a_label_is_never_drawn_as_a_box', () => {
		expect(tokens).not.toMatch(/^\.field\b/m);
		// A contenteditable `role="textbox"` (the template editor's codes as chips, review 2.3) is a
		// real input, so it may wear the input look.
		const other = files
			.filter((f) => [...f.text.matchAll(/<(?!input|select|textarea)[a-z]+\s[^<>]*>/g)].some((m) => /class="input\b/.test(m[0]) && !/role="textbox"/.test(m[0])))
			.map((f) => f.name);
		expect(other).toEqual([]);
	});

	it('control_sizes_come_from_the_tokens_not_a_raw_44px_min_height', () => {
		// 36 px on a desktop, 44 px on touch: both come from --hit (and --hit-s, --hit-icon).
		const raw = files
			.filter((f) => /^lib\/(ui|theme)\//.test(f.name) && /\.(svelte|css)$/.test(f.name))
			.flatMap((f) => [...f.text.matchAll(/min-height:\s*44px/g)].map(() => f.name));
		expect(raw).toEqual([]);
		expect(tokens).toMatch(/--hit: 36px;/);
		expect(tokens).toMatch(/--hit-s: 28px;/);
		expect(tokens).toMatch(/--hit-icon: 32px;/);
		expect(tokens).toMatch(/@media \(pointer: coarse\), \(max-width: 767px\) \{\s*:root \{\s*--hit: 44px;/);
	});
});
