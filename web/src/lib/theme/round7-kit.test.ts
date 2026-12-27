import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

// Round 7, area 6: what the e2e runs cannot reach (a Windows contrast theme, an Apollo wait, a
// meeting booked in Google) is held here on the source.
const src = (rel: string) => readFileSync(fileURLToPath(new URL(rel, import.meta.url)), 'utf8');

/** The Meter's rule (round 6, ux #5) for the given selectors: drawn in the theme's text colour. */
const forced = (selectors: string) =>
	new RegExp(`@media \\(forced-colors: active\\) \\{\\s*${selectors.replace(/[.:()]/g, (c) => `\\${c}`).replace(/, /g, ',\\s*')} \\{\\s*forced-color-adjust: none;\\s*background: CanvasText;`);

describe('fill-only marks keep showing in Windows contrast themes (6.9)', () => {
	it('the scrubber: its played part and its comment ticks', () => {
		expect(src('../media/Scrubber.svelte')).toMatch(forced('.fill, .tick'));
	});
	it("the bell's unread dot", () => {
		expect(src('../notify/NoticeBell.svelte')).toMatch(forced('.dot'));
	});
	it("the nav's dots", () => {
		expect(src('./ui-kit.css')).toMatch(forced('.ui-navrow__dot, .ui-navrow__chip.accent::before'));
	});
});

describe('"Stop waiting" on an Apollo list (6.9)', () => {
	const start = src('../sales/imports/ImportStart.svelte');
	it('puts the focus on "Check the list", as the pressed button goes', () => {
		const stop = start.slice(start.indexOf('function stopWaiting()'), start.indexOf('}', start.indexOf('checkBtn?.focus()')));
		expect(stop).toContain('stopped = true;');
		expect(stop).toContain('void tick().then(() => checkBtn?.focus());');
		expect(start).toMatch(/<button type="button" class="btn" bind:this=\{checkBtn\}[^\n]*data-testid="import-check"/);
	});
	it('says "Stopped waiting." in the live line', () => {
		expect(start).toMatch(/aria-live="polite" data-testid="import-reading">\{#if reading\}[^{]*\{:else if stopped\}Stopped waiting\.\{\/if\}/);
	});
});

describe('the table box (6.7)', () => {
	const table = src('../ui/table/DataTable.svelte');
	it('is as tall as its rows, up to the window, never a fixed height', () => {
		expect(table).toContain('style:max-height={`${gridH}px`}');
		expect(table).not.toContain('style:height={`${gridH}px`}');
	});
	it('fades at its foot while rows are cut off below', () => {
		expect(table).toMatch(/\.scroller\[data-more-bottom\] \{\s*mask-image: linear-gradient\(to bottom, #000 calc\(100% - 36px\), transparent\);/);
		expect(table).toContain("node.toggleAttribute('data-more-bottom', edgesY(node).bottom)");
	});
	it('keeps a faint chevron on a tight heading', () => {
		expect(table).toMatch(/\.headrow :global\(\.head\[data-tight\]::after\) \{[^}]*border-inline-end: 1\.5px solid var\(--text-2\);/);
	});
});

describe('names and buttons on the lead page (6.10)', () => {
	it("never breaks a person's name in the header's line", () => {
		const lead = src('../../routes/(app)/sales/people/[id]/+page.svelte');
		expect(lead).toContain('{#if m.name}<span class="nm">{m.name}</span>{/if}');
		expect(lead).toMatch(/\.nm \{\s*white-space: nowrap;/);
	});
	it("puts a meeting's Move and Cancel meeting together on a row of their own", () => {
		const line = src('../sales/google/MeetingLine.svelte');
		// Edit guests (the owner, 27 Dec) sits between them on the same row.
		expect(line).toMatch(/<div class="acts" data-testid="meeting-acts">\s*<button[^\n]*data-testid="meeting-move">Move<\/button>\s*<button[^\n]*data-testid="meeting-edit-guests">Edit guests<\/button>\s*<button[^\n]*data-testid="meeting-cancel">Cancel meeting<\/button>\s*<\/div>/);
		expect(line).toMatch(/\.acts \{\s*flex: 1 1 100%;/);
	});
});
