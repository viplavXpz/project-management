/**
 * Helpers of the markets specs: calling hours for a test, and a lead's clock set to night.
 *
 * Calling hours are off in the e2e seed (so a run at any hour presses Call without a question)
 * and a test that needs them turns them on.
 */
import { expect, type Page } from '@playwright/test';
import { call } from './sales-crawl-world';
import { API } from './stack';

/** Calling hours on for this test: the e2e fixture turns them off (`/api/dev/sales/calling-hours`). */
export async function callingHoursOn(page: Page): Promise<void> {
	const res = await page.request.post(`${API}/api/dev/sales/calling-hours`, { data: { on: true } });
	expect(res.status(), await res.text()).toBe(200);
}

/** One city zone for every hour of offset from UTC, so one of them is always at night. */
const ZONES = [
	'Pacific/Honolulu',
	'America/Anchorage',
	'America/Los_Angeles',
	'America/Denver',
	'America/Chicago',
	'America/New_York',
	'America/Halifax',
	'America/Sao_Paulo',
	'Atlantic/South_Georgia',
	'Atlantic/Cape_Verde',
	'Europe/London',
	'Europe/Paris',
	'Europe/Athens',
	'Europe/Moscow',
	'Asia/Dubai',
	'Asia/Karachi',
	'Asia/Dhaka',
	'Asia/Bangkok',
	'Asia/Singapore',
	'Asia/Tokyo',
	'Australia/Brisbane',
	'Pacific/Noumea',
	'Pacific/Auckland',
	'Pacific/Kiritimati'
];

function hourIn(zone: string, at: Date): number {
	return Number(new Intl.DateTimeFormat('en-GB', { timeZone: zone, hour: '2-digit', hourCycle: 'h23' }).format(at));
}

/** A zone whose clock is well outside 9:00-19:00 now and for the next hour (00:00 to 07:59, or
 *  20:00 to 23:59), so a test never runs across 9:00 or 19:00 there. */
export function nightZone(now: Date = new Date()): string {
	const later = new Date(now.getTime() + 60 * 60_000);
	const night = (h: number) => h <= 7 || h >= 20;
	const zone = ZONES.find((z) => night(hourIn(z, now)) && night(hourIn(z, later)));
	if (!zone) throw new Error('No zone is at night now: the list of zones is missing an offset.');
	return zone;
}

/** The lead's own clock set to `zone` (through the API, as whoever is signed in). */
export async function setLeadZone(page: Page, id: string, zone: string): Promise<void> {
	const before = await call(page, 'GET', `/api/sales/people/${id}`);
	const r = await call(page, 'PATCH', `/api/sales/people/${id}`, { updated_at: before.json?.updated_at, time_zone: zone });
	expect(r.status, r.text).toBe(200);
}
