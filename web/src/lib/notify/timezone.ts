/** The person's time zone: detected from the browser and sent once, unless they chose one. */

export interface StoredZone {
	tz: string;
	/** `browser`, `manual` or `default` (nothing stored yet). */
	source: string;
}

/** Some browsers still say Asia/Calcutta for India: one zone, one name. */
export const canonicalZone = (tz: string): string => (tz === 'Asia/Calcutta' ? 'Asia/Kolkata' : tz);

/** The browser's zone, or `null` when it cannot say. */
export function detectTimeZone(): string | null {
	try {
		return canonicalZone(Intl.DateTimeFormat().resolvedOptions().timeZone) || null;
	} catch {
		return null;
	}
}

/** Send the detected zone only when there is one, it differs from what is stored, and the
 *  person did not choose their own on the settings page. */
export function shouldSendTimeZone(detected: string | null, stored: StoredZone): boolean {
	if (!detected) return false;
	if (stored.source === 'manual') return false;
	return detected !== stored.tz;
}

/** The IANA names for the select: the browser's list, with `current` and the detected zone
 *  always present, sorted. */
export function zoneNames(current: string, detected: string | null): string[] {
	let names: string[] = [];
	try {
		const intl = Intl as unknown as { supportedValuesOf?: (k: string) => string[] };
		names = intl.supportedValuesOf?.('timeZone') ?? [];
	} catch {
		names = [];
	}
	const all = new Set([...names, 'Asia/Kolkata', current, ...(detected ? [detected] : [])].map(canonicalZone));
	return [...all].sort();
}

/** "India, IST", "London, GMT", "New York, GMT-5": the place, and its short name today. */
export function zoneLabel(tz: string, at: Date = new Date()): string {
	const zone = canonicalZone(tz);
	if (zone === 'Asia/Kolkata') return 'India, IST';
	const place = (zone.split('/').pop() ?? zone).replaceAll('_', ' ');
	try {
		const short = new Intl.DateTimeFormat('en-GB', { timeZone: zone, timeZoneName: 'short' })
			.formatToParts(at)
			.find((p) => p.type === 'timeZoneName')?.value;
		return short && short !== place ? `${place}, ${short}` : place;
	} catch {
		return place;
	}
}

/** The choices of the select, by name. */
export function zoneOptions(current: string, detected: string | null): { value: string; label: string }[] {
	return zoneNames(current, detected)
		.map((value) => ({ value, label: `${zoneLabel(value)}${value === detected ? ' (detected)' : ''}` }))
		.sort((a, b) => a.label.localeCompare(b.label));
}
