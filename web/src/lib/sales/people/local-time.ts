/** The person's own time of day, for the header ("her time 15:26") and the working-hours cue. */

function parts(zone: string, now: Date): { h: number; m: number } | null {
	try {
		const f = new Intl.DateTimeFormat('en-GB', {
			timeZone: zone,
			hour: 'numeric',
			minute: 'numeric',
			hourCycle: 'h23'
		});
		const p = f.formatToParts(now);
		const h = Number(p.find((x) => x.type === 'hour')?.value);
		const m = Number(p.find((x) => x.type === 'minute')?.value);
		return Number.isFinite(h) && Number.isFinite(m) ? { h: h % 24, m } : null;
	} catch {
		return null;
	}
}

/** "15:26" in `zone` (the app's one 24-hour clock, review 2.2); '' when the zone is not known. */
export function localTime(zone: string | null | undefined, now: Date = new Date()): string {
	if (!zone) return '';
	const t = parts(zone, now);
	if (!t) return '';
	return `${String(t.h).padStart(2, '0')}:${String(t.m).padStart(2, '0')}`;
}

function minutesOf(hhmm: string): number {
	const [h, m] = hhmm.split(':').map(Number);
	return (h ?? 0) * 60 + (m ?? 0);
}

/** Is it between `from` and `to` ("09:00", "18:00") in `zone`? False when the zone is unknown. */
export function insideHours(
	zone: string | null | undefined,
	now: Date,
	from: string,
	to: string
): boolean {
	if (!zone) return false;
	const t = parts(zone, now);
	if (!t) return false;
	const at = t.h * 60 + t.m;
	return at >= minutesOf(from) && at < minutesOf(to);
}

/** "India" for "IN" (a code is not a name a rep reads); empty for anything that is not a two-letter code. */
export function countryNameOf(code: string | null | undefined): string {
	const c = (code ?? '').trim().toUpperCase();
	if (!/^[A-Z]{2}$/.test(c)) return '';
	try {
		const name = new Intl.DisplayNames(['en-GB'], { type: 'region' }).of(c);
		return name && name !== c ? name : '';
	} catch {
		return '';
	}
}

/** Codes Intl names that are not countries. */
const NOT_COUNTRIES = new Set(['EU', 'EZ', 'UN', 'QO', 'ZZ', 'XA', 'XB', 'AA', 'QM', 'QN', 'QP', 'QQ', 'QR', 'QS', 'QT', 'QU', 'QV', 'QW', 'QX', 'QY', 'QZ', 'XC', 'XD', 'XE', 'XF', 'XG', 'XH', 'XI', 'XJ', 'XL', 'XM', 'XN', 'XO', 'XP', 'XQ', 'XR', 'XS', 'XT', 'XU', 'XV', 'XW', 'XX', 'XY', 'XZ']);

let countryList: { value: string; label: string }[] | null = null;

/** Every country by its name ("India"), for the lead's Country choice (review 8.3: the code and
 *  the name are never shown one under the other). `keep` stays listed even when unknown. */
export function countryOptions(keep: string | null | undefined): { value: string; label: string }[] {
	if (!countryList) {
		const out: { value: string; label: string }[] = [];
		for (let a = 65; a <= 90; a++)
			for (let b = 65; b <= 90; b++) {
				const code = String.fromCharCode(a, b);
				if (NOT_COUNTRIES.has(code)) continue;
				const name = countryNameOf(code);
				if (name) out.push({ value: code, label: name });
			}
		countryList = out.sort((x, y) => x.label.localeCompare(y.label));
	}
	const k = (keep ?? '').trim().toUpperCase();
	return k && !countryList.some((o) => o.value === k) ? [{ value: k, label: k }, ...countryList] : countryList;
}

/** The main zone of each country the studio calls (the server's list, `zone_for_country`). */
const ZONES: Record<string, string> = {
	AE: 'Asia/Dubai',
	AR: 'America/Argentina/Buenos_Aires',
	AT: 'Europe/Vienna',
	AU: 'Australia/Sydney',
	BD: 'Asia/Dhaka',
	BE: 'Europe/Brussels',
	BH: 'Asia/Bahrain',
	BR: 'America/Sao_Paulo',
	CA: 'America/Toronto',
	CH: 'Europe/Zurich',
	CL: 'America/Santiago',
	CN: 'Asia/Shanghai',
	CO: 'America/Bogota',
	CZ: 'Europe/Prague',
	DE: 'Europe/Berlin',
	DK: 'Europe/Copenhagen',
	EG: 'Africa/Cairo',
	ES: 'Europe/Madrid',
	FI: 'Europe/Helsinki',
	FR: 'Europe/Paris',
	GB: 'Europe/London',
	GR: 'Europe/Athens',
	HK: 'Asia/Hong_Kong',
	ID: 'Asia/Jakarta',
	IE: 'Europe/Dublin',
	IL: 'Asia/Jerusalem',
	IN: 'Asia/Kolkata',
	IT: 'Europe/Rome',
	JP: 'Asia/Tokyo',
	KE: 'Africa/Nairobi',
	KR: 'Asia/Seoul',
	KW: 'Asia/Kuwait',
	LK: 'Asia/Colombo',
	MX: 'America/Mexico_City',
	MY: 'Asia/Kuala_Lumpur',
	NG: 'Africa/Lagos',
	NL: 'Europe/Amsterdam',
	NO: 'Europe/Oslo',
	NP: 'Asia/Kathmandu',
	NZ: 'Pacific/Auckland',
	OM: 'Asia/Muscat',
	PH: 'Asia/Manila',
	PK: 'Asia/Karachi',
	PL: 'Europe/Warsaw',
	PT: 'Europe/Lisbon',
	QA: 'Asia/Qatar',
	RU: 'Europe/Moscow',
	SA: 'Asia/Riyadh',
	SE: 'Europe/Stockholm',
	SG: 'Asia/Singapore',
	TH: 'Asia/Bangkok',
	TR: 'Europe/Istanbul',
	TW: 'Asia/Taipei',
	UA: 'Europe/Kyiv',
	US: 'America/New_York',
	VN: 'Asia/Ho_Chi_Minh',
	ZA: 'Africa/Johannesburg'
};

/** The lead's zone: the stored one, else their country's main zone; null when neither is known. */
export function leadZone(zone: string | null | undefined, country: string | null | undefined): string | null {
	return zone || ZONES[(country ?? '').trim().toUpperCase()] || null;
}

/** The calling codes of the countries in `ZONES`, longest first when read. */
const CALLING_CODES: Record<string, string> = {
	'1': 'US', '7': 'RU', '20': 'EG', '27': 'ZA', '30': 'GR', '31': 'NL', '32': 'BE', '33': 'FR',
	'34': 'ES', '39': 'IT', '41': 'CH', '43': 'AT', '44': 'GB', '45': 'DK', '46': 'SE', '47': 'NO',
	'48': 'PL', '49': 'DE', '52': 'MX', '54': 'AR', '55': 'BR', '56': 'CL', '57': 'CO', '60': 'MY',
	'61': 'AU', '62': 'ID', '63': 'PH', '64': 'NZ', '65': 'SG', '66': 'TH', '81': 'JP', '82': 'KR',
	'84': 'VN', '86': 'CN', '90': 'TR', '91': 'IN', '92': 'PK', '94': 'LK', '234': 'NG', '254': 'KE',
	'351': 'PT', '353': 'IE', '358': 'FI', '380': 'UA', '420': 'CZ', '852': 'HK', '880': 'BD',
	'886': 'TW', '965': 'KW', '966': 'SA', '968': 'OM', '971': 'AE', '972': 'IL', '973': 'BH',
	'974': 'QA', '977': 'NP'
};

/** The country of a number in international form ("+44 7400 123456" is GB); null when its code
 *  is not one the studio calls. Only where nothing better is known: the lead's own zone and
 *  country come first (`leadZone`). */
export function countryOfPhone(e164: string | null | undefined): string | null {
	const digits = (e164 ?? '').trim().replace(/[^\d+]/g, '');
	if (!digits.startsWith('+')) return null;
	for (const len of [3, 2, 1]) {
		const c = CALLING_CODES[digits.slice(1, 1 + len)];
		if (c) return c;
	}
	return null;
}
