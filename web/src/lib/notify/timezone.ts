/** The person's time zone: detected from the browser and sent once, unless they chose one. */

export interface StoredZone {
	tz: string;
	/** `browser`, `manual` or `default` (nothing stored yet). */
	source: string;
}

/** The browser's zone, or `null` when it cannot say. */
export function detectTimeZone(): string | null {
	try {
		return Intl.DateTimeFormat().resolvedOptions().timeZone || null;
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
	const all = new Set([...names, 'Asia/Kolkata', current]);
	if (detected) all.add(detected);
	return [...all].sort();
}
