/** Wording for an archived project's media (Plan 8 H5): pure, so it is unit-tested. */

import { STUDIO_ZONE } from '$lib/format';

const DAY = new Intl.DateTimeFormat('en-GB', {
	day: 'numeric',
	month: 'short',
	year: 'numeric',
	timeZone: STUDIO_ZONE
});

/** "2 Dec 2026" in IST (the year too: a restore date can fall in the next year). */
export function shortDay(instant: string): string {
	const at = new Date(instant);
	return Number.isNaN(at.getTime()) ? instant : DAY.format(at);
}

/** Bytes as "3.2 GB", "540 MB", "12 KB". */
export function sizeText(bytes: number): string {
	const units = ['bytes', 'KB', 'MB', 'GB', 'TB'];
	let value = bytes;
	let unit = 0;
	while (value >= 1024 && unit < units.length - 1) {
		value /= 1024;
		unit += 1;
	}
	const shown = unit === 0 || value >= 10 ? Math.round(value).toString() : value.toFixed(1);
	return `${shown} ${units[unit]}`;
}

/** "1 file", "3 files". */
export function filesText(n: number): string {
	return `${n} ${n === 1 ? 'file' : 'files'}`;
}

/** What an archived project still keeps. */
export function keptLine(files: number, bytes: number): string {
	if (files === 0) return 'No media is stored for this project.';
	return `${filesText(files)} (${sizeText(bytes)}) ${files === 1 ? 'is' : 'are'} kept for this archived project.`;
}

export interface DeletedMedia {
	deleted_at: string;
	deleted_by: string;
	files: number;
	restore_until: string;
	restorable: boolean;
	/** Every file has been queued for purge (the API's `purged`). */
	purged?: boolean;
}

/** "Media deleted on 2 Dec 2026 by Asha · Restore until 1 Jan 2027", or why it can no longer be
 *  restored: being removed (some files queued for purge) or removed (all of them). */
export function mediaDeletedLine(d: DeletedMedia): string {
	const head = `Media deleted on ${shortDay(d.deleted_at)} by ${d.deleted_by}`;
	if (d.restorable) return `${head} · Restore until ${shortDay(d.restore_until)}`;
	return d.purged ? `${head} · Removed from storage` : `${head} · Being removed from storage`;
}
