import { readFileSync, readdirSync } from 'node:fs';
import { join, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

// No native browser controls anywhere in the app (sales redesign, Part 6): they look and behave
// differently in every browser and cannot take the portal's look. Use `Select`, `SuggestInput`,
// `DatePicker`, a time `Select` (`$lib/admin/hours.ts`) and the drop zone of `BriefFiles`.

const SRC = fileURLToPath(new URL('../..', import.meta.url));
const files = (readdirSync(SRC, { recursive: true }) as string[])
	.filter((f) => f.endsWith('.svelte'))
	.map((f) => {
		const text = readFileSync(join(SRC, f), 'utf8')
			.replace(/<!--[\s\S]*?-->/g, '')
			.replace(/\/\*[\s\S]*?\*\//g, '');
		return { name: f.split(sep).join('/'), text };
	});

/** Every `<input ...>` tag, braces inside attributes (arrow functions) included. */
const inputs = (text: string) => text.match(/<input\b(?:[^>{]|\{[^}]*\})*>/g) ?? [];
const isSales = (name: string) => name.startsWith('lib/sales/') || name.startsWith('routes/(app)/sales/');
const names = (hit: (text: string) => boolean, only: (name: string) => boolean = () => true) =>
	files.filter((f) => only(f.name) && hit(f.text)).map((f) => f.name);

const nativeSelect = (t: string) => /<select\b|<datalist\b/.test(t);
const nativeDateOrTime = (t: string) => inputs(t).some((i) => /type=["'](date|time|datetime-local|month|week)["']/.test(i));
/** A file input the person sees: the one that is not `hidden` or visually hidden behind a button. */
const visibleFile = (t: string) =>
	inputs(t).some((i) => /type=["']file["']/.test(i) && !/\bhidden\b|visually-hidden|sr-only/.test(i));

// Sales screens still to be changed by the sales lanes; each lane removes its own lines.
const SALES_TIME_FIELDS = [
	'lib/sales/day/DaySettings.svelte',
	'lib/sales/google/BookMeeting.svelte',
	'lib/sales/google/MeetingLine.svelte',
	'lib/sales/people/StatusPicker.svelte'
];
const SALES_VISIBLE_FILES = ['lib/sales/imports/ImportStart.svelte'];

describe('no native controls', () => {
	it('no_select_or_datalist_anywhere', () => {
		expect(names(nativeSelect)).toEqual([]);
	});

	it('no_date_or_time_field_outside_the_known_sales_screens', () => {
		expect(names(nativeDateOrTime, (n) => !isSales(n))).toEqual([]);
		expect(names(nativeDateOrTime, isSales).sort()).toEqual(SALES_TIME_FIELDS);
	});

	it('no_visible_file_field_outside_the_known_sales_screens', () => {
		expect(names(visibleFile, (n) => !isSales(n))).toEqual([]);
		expect(names(visibleFile, isSales).sort()).toEqual(SALES_VISIBLE_FILES);
	});

	it('checkbox_rows_and_data_tables_have_one_shared_style', () => {
		// `.check`, `.checks` and `table.data` live in ui-kit.css; a page does not restyle them.
		const own = (re: RegExp) => names((t) => re.test(t.replace(/^[\s\S]*?<style[^>]*>/, '')));
		expect(own(/^\s*\.check\s*[,{]/m)).toEqual([]);
		expect(own(/^\s*\.checks\s*[,{]/m)).toEqual([]);
	});

	it('reordering_is_move_up_and_move_down_in_the_row_menu_not_up_and_down_buttons', () => {
		// `moveEntries` in menu-order.ts. The ones left are sales screens for their lanes to change.
		const pair = (t: string) => />\s*(Up|Down)\s*<\/button>/.test(t);
		expect(names(pair)).toEqual(['lib/sales/imports/ListOrder.svelte', 'lib/sales/people/StatusSettings.svelte']);
	});

	it('the_guard_sees_what_it_should', () => {
		expect(nativeSelect('<select class="input"></select>')).toBe(true);
		expect(nativeDateOrTime('<input class="input" type="time" onchange={(e) => go(e)} />')).toBe(true);
		expect(visibleFile('<input type="file" onchange={(e) => go(e)} />')).toBe(true);
		expect(visibleFile('<input type="file" hidden onchange={(e) => go(e)} />')).toBe(false);
		expect(visibleFile('<input class="visually-hidden" type="file" />')).toBe(false);
		expect(nativeDateOrTime('<input type="checkbox" />')).toBe(false);
	});
});
