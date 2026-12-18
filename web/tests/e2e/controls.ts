/**
 * Helpers that choose a value in a control, whether the page draws it as a browser control
 * (`<select>`, `<input type="date">`) or as the app's own (`ui/Select`, `ui/DatePicker`). A spec
 * written with these passes before and after a control is replaced.
 */
import type { Locator } from '@playwright/test';

const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

function escapeRe(text: string): string {
	return text.replace(/[.*+?^$()|{}[\]\\]/g, '\\$&');
}

/** Choose an option by its visible label (a string is the whole label, a RegExp the first match). */
export async function pickOption(control: Locator, option: string | RegExp): Promise<void> {
	const native = await control.evaluate((el) => el.tagName === 'SELECT');
	if (native) {
		if (typeof option === 'string') {
			await control.selectOption({ label: option });
			return;
		}
		const labels = await control.locator('option').allTextContents();
		const index = labels.findIndex((l) => option.test(l.trim()));
		if (index < 0) throw new Error(`No option matches ${option}; the options are: ${labels.join(' | ')}`);
		await control.selectOption({ index });
		return;
	}
	await control.click();
	const options = control.page().getByRole('option');
	if (typeof option === 'string') {
		// An option may carry a hint after its label, so fall back to a name that starts with it.
		const whole = options.filter({ hasText: new RegExp('^\\s*' + escapeRe(option) + '\\s*$') });
		const target = (await whole.count()) > 0 ? whole.first() : control.page().getByRole('option', { name: option }).first();
		await target.click();
	} else {
		await options.filter({ hasText: option }).first().click();
	}
}

/** Choose a day (`YYYY-MM-DD`) in a date field. */
export async function pickDate(control: Locator, ymd: string): Promise<void> {
	const native = await control.evaluate((el) => el instanceof HTMLInputElement && el.type === 'date');
	if (native) {
		await control.fill(ymd);
		return;
	}
	await control.click();
	const calendar = control.page().locator('.ui-cal');
	await showMonth(calendar, ymd);
	await calendar.locator(`.ui-cal__day[data-value="${ymd}"]`).click();
}

/** Turn an open calendar to the month of a day. */
export async function showMonth(calendar: Locator, ymd: string): Promise<void> {
	const [year, month] = ymd.split('-').map(Number);
	const heading = calendar.locator('.ui-cal__heading');
	await heading.waitFor();
	for (let step = 0; step < 240; step++) {
		const [name, y] = ((await heading.textContent()) ?? '').trim().split(/\s+/);
		if (!MONTHS.includes(name)) throw new Error(`showMonth: cannot read the calendar heading "${name} ${y}"`);
		const shown = Number(y) * 12 + MONTHS.indexOf(name);
		const wanted = year * 12 + (month - 1);
		if (shown === wanted) break;
		await calendar.locator('.ui-cal__nav').nth(shown < wanted ? 1 : 0).click();
	}
}
