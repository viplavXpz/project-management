/** Wording for an archived project's media (Plan 8 H5): pure, so it is unit-tested. */

import { STUDIO_ZONE } from '$lib/format';

const DAY = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short', timeZone: STUDIO_ZONE });

/** "2 Dec" in IST. */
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

export interface DeletedMedia {
	deleted_at: string;
	deleted_by: string;
	files: number;
	restore_until: string;
	restorable: boolean;
}

/** "Media deleted on 2 Dec by Asha · Restore until 1 Jan", or why it can no longer be restored. */
export function mediaDeletedLine(d: DeletedMedia): string {
	const head = `Media deleted on ${shortDay(d.deleted_at)} by ${d.deleted_by}`;
	return d.restorable
		? `${head} · Restore until ${shortDay(d.restore_until)}`
		: `${head} · Being removed from storage`;
}
