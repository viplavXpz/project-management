/** Display text for sizes, durations and upload time estimates. */

const UNITS = ['KB', 'MB', 'GB', 'TB'];

/**
 * A size in binary units with the familiar labels (1 KB = 1024 bytes), so the 10 GiB upload
 * limit reads "10 GB" as the studio states it. One decimal below 100, none above.
 */
export function formatBytes(bytes: number): string {
	if (!Number.isFinite(bytes) || bytes < 0) return '';
	if (bytes < 1024) return bytes === 1 ? '1 byte' : `${Math.round(bytes)} bytes`;
	let value = bytes / 1024;
	let unit = 0;
	while (value >= 1024 && unit < UNITS.length - 1) {
		value /= 1024;
		unit += 1;
	}
	const text = value >= 100 ? String(Math.round(value)) : String(Math.round(value * 10) / 10);
	return `${text} ${UNITS[unit]}`;
}

/** A media duration as `m:ss`, or `h:mm:ss` from an hour (rounded down to the second). */
export function formatDuration(ms: number | null | undefined): string {
	if (ms == null || !Number.isFinite(ms) || ms < 0) return '';
	const total = Math.floor(ms / 1000);
	const h = Math.floor(total / 3600);
	const m = Math.floor((total % 3600) / 60);
	const s = String(total % 60).padStart(2, '0');
	return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${s}` : `${m}:${s}`;
}

/** How long an upload still needs, in words ("about 6 min left"); empty while unknown. */
export function formatEta(seconds: number | null | undefined): string {
	if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return '';
	if (seconds < 45) return 'less than a minute left';
	const minutes = Math.max(1, Math.round(seconds / 60));
	if (minutes < 90) return `about ${minutes} min left`;
	const h = Math.floor(minutes / 60);
	const m = minutes % 60;
	return m === 0 ? `about ${h} h left` : `about ${h} h ${m} min left`;
}
