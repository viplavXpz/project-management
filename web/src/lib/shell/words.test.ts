import { readFileSync, readdirSync } from 'node:fs';
import { join, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

// UI redesign, Task P8: the words and addresses of the old menu are gone from what people read and
// from where the app links. Not looked at: tests, the generated API files, the old-address
// redirects (`/admin`, `/sales/settings`) and the old-address table in `shell/items.ts`.
// Comments are not read (stripped first), so they may remember the old names.

const SRC = fileURLToPath(new URL('../..', import.meta.url));
const REDIRECTS = ['routes/(app)/admin/', 'routes/(app)/sales/settings/', 'routes/(app)/[...rest=page]/', 'lib/api/'];

function stripComments(text: string): string {
	return text
		.replace(/<!--[\s\S]*?-->/g, '')
		.replace(/\/\*[\s\S]*?\*\//g, '')
		.replace(/(^|[\s;{},)])\/\/[^\n]*/g, '$1');
}

const files = (readdirSync(SRC, { recursive: true }) as string[])
	.map((f) => f.split(sep).join('/'))
	.filter((f) => /\.(svelte|ts|js|md|css)$/.test(f))
	.filter((f) => !/\.(test|spec)\.[tj]s$/.test(f) && !f.includes('/tests/'))
	.filter((f) => !REDIRECTS.some((r) => f.startsWith(r)))
	.map((name) => {
		let text = stripComments(readFileSync(join(SRC, name), 'utf8'));
		if (name === 'lib/shell/items.ts') {
			// the table of old addresses and its one lookup
			text = text.replace(/^.*\['\/(admin|sales\/settings)[^\n]*$/gm, '').replace(/^.*path === '\/admin'.*$/gm, '');
		}
		return { name, text };
	});

const hits = (re: RegExp) => files.filter((f) => re.test(f.text)).map((f) => f.name);

describe('the old menu is gone from the words', () => {
	it('sources_exist_to_scan', () => {
		expect(files.length).toBeGreaterThan(300);
	});
	it('no_top_bar', () => {
		expect(hits(/top bar/i)).toEqual([]);
	});
	it('no_admin_arrow', () => {
		expect(hits(/(Admin|Sales)\s*(>|&gt;|›|→|->)/)).toEqual([]);
	});
	it('no_sales_tab', () => {
		expect(hits(/Sales tab/i)).toEqual([]);
	});
	it('the_help_document_points_at_the_sidebar_and_settings', () => {
		const doc = readFileSync(join(SRC, '../../docs/operations/correcting-recorded-decisions.md'), 'utf8');
		expect(doc).not.toMatch(/Admin\s*(>|→)|top bar|Sales tab/i);
		expect(doc).toContain('Settings > People');
	});
	it('no_old_page_addresses', () => {
		// page addresses only: not `/api/admin…`, not `$lib/admin…`, not import paths
		expect(hits(/(?<=["'`(\s=\[>{])\/(admin|sales\/settings)\b/)).toEqual([]);
	});
});
