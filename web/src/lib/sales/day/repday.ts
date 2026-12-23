/** Words and checks for a rep's day settings. */
import { marketLabel, marketOfCountry, type Market } from '../market';

/** The dialog's Market choice: nothing chosen yet, a market, or none (no hand-out). */
export type MarketChoice = Market | 'none' | '';

/** Where the choice starts: the saved market; the sales manager and Admins may have none. */
export function marketChoice(r: { market?: Market | null; is_lead?: boolean }): MarketChoice {
	return r.market ?? (r.is_lead ? 'none' : '');
}

/** An SDR must work a market: what Save says, or '' when the choice is fine. */
export function marketProblem(choice: MarketChoice, isLead: boolean): string {
	return choice === '' || (choice === 'none' && !isLead) ? "Choose the SDR's market." : '';
}

/** Lead preferences narrow only within the market: the chosen countries that still fit. */
export function keepCountries(choice: MarketChoice, countries: string[]): string[] {
	if (choice !== 'india' && choice !== 'international') return countries;
	return countries.filter((c) => marketOfCountry(c) === choice);
}

/** The lists of Lead preferences in the market: those of the other market are dropped. A list
 *  that cannot be read is kept (the server says no if it must). */
export function listsInMarket(
	choice: MarketChoice,
	ids: string[],
	lists: { id: string; name?: string | null; market?: Market | null }[]
): { kept: string[]; dropped: string[] } {
	if (choice !== 'india' && choice !== 'international') return { kept: ids, dropped: [] };
	const kept: string[] = [];
	const dropped: string[] = [];
	for (const id of ids) {
		const l = lists.find((x) => x.id === id);
		if (l?.market && l.market !== choice) dropped.push(l.name || 'A list');
		else kept.push(id);
	}
	return { kept, dropped };
}

const listOf = (names: string[]) => (names.length === 1 ? names[0] : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`);

/** What the dialog says of saved Lead preferences outside the SDR's market, the market unchanged:
 *  kept as they were. A country can be removed in the picker; a list has no control here, so it
 *  is only said to be kept. "United Arab Emirates is outside India: kept as it was. Remove it if
 *  it's no longer needed." */
export function outsideText(countries: string[], lists: string[], choice: MarketChoice): string {
	if (choice !== 'india' && choice !== 'international') return '';
	const out: string[] = [];
	const m = marketLabel(choice);
	if (countries.length === 1) out.push(`${countries[0]} is outside ${m}: kept as it was. Remove it if it's no longer needed.`);
	else if (countries.length > 1) out.push(`${listOf(countries)} are outside ${m}: kept as they were. Remove them if they're no longer needed.`);
	if (lists.length === 1) out.push(`The list ${lists[0]} is outside ${m}: kept as it was.`);
	else if (lists.length > 1) out.push(`The lists ${listOf(lists)} are outside ${m}: kept as they were.`);
	return out.join(' ');
}

/** A change of market: the chosen countries of the old market are unticked. Back on the saved
 *  market, the saved ones come back. */
export function switchMarket(
	saved: Market | null | undefined,
	choice: MarketChoice,
	savedCountries: string[],
	current: string[]
): { countries: string[]; removed: string[] } {
	if (choice !== 'india' && choice !== 'international') return { countries: current, removed: [] };
	if (saved === choice) return { countries: [...savedCountries], removed: [] };
	const countries = keepCountries(choice, current);
	return { countries, removed: current.filter((c) => !countries.includes(c)) };
}

/** What the dialog says when a change of market takes Lead preferences out: "Taken out of Lead
 *  preferences, outside International: India and Hot list." */
export function takenOutText(names: string[], choice: MarketChoice): string {
	if (names.length === 0 || (choice !== 'india' && choice !== 'international')) return '';
	return `Taken out of Lead preferences, outside ${marketLabel(choice)}: ${listOf(names)}.`;
}

/** The toast after a save; says so when fresh leads went back to the old market's pool. */
export function daySavedText(name: string, before: Market | null | undefined, returned: number): string {
	const saved = `${name}'s day saved`;
	if (returned <= 0 || !before) return saved;
	const leads = returned === 1 ? '1 fresh lead' : `${returned} fresh leads`;
	return `${saved}. ${leads} went back to the ${marketLabel(before)} pool.`;
}

export const DAY_MESSAGES: Record<string, string> = {
	target_out_of_range: 'The target must be between 1 and 500.',
	working_days_invalid: 'Choose at least one working day.',
	time_zone_invalid: 'Use a time zone such as Asia/Kolkata or Europe/London.',
	away_dates_invalid: 'Each away period must end on or after its first day.',
	market_required: "Choose the SDR's market.",
	country_not_in_market: "A country in Lead preferences is not in the SDR's market.",
	list_not_in_market: "A list in Lead preferences is not in the SDR's market."
};

export const WEEKDAYS: [number, string, string][] = [
	[1, 'Mon', 'Monday'],
	[2, 'Tue', 'Tuesday'],
	[3, 'Wed', 'Wednesday'],
	[4, 'Thu', 'Thursday'],
	[5, 'Fri', 'Friday'],
	[6, 'Sat', 'Saturday'],
	[7, 'Sun', 'Sunday']
];

/** "Mon to Fri", "Mon to Sat", "Mon, Wed, Fri". */
export function daysText(days: number[]): string {
	const d = [...new Set(days)].sort((a, b) => a - b);
	if (d.length === 0) return 'No working days';
	const short = (n: number) => WEEKDAYS[n - 1]?.[1] ?? String(n);
	const run = d.every((n, i) => i === 0 || n === d[i - 1] + 1);
	if (run && d.length >= 3) return `${short(d[0])} to ${short(d[d.length - 1])}`;
	return d.map(short).join(', ');
}

/** "IN, AE" typed by a person → ["IN", "AE"]; anything not two letters is dropped. */
export function parseCountries(text: string): string[] {
	return [
		...new Set(
			text
				.split(/[\s,]+/)
				.map((c) => c.trim().toUpperCase())
				.filter((c) => /^[A-Z]{2}$/.test(c))
		)
	];
}

/** One line about a rep's day: "50 a day · Mon to Fri · Asia/Kolkata · takes IN, AE". */
export function repLine(r: {
	day: { target: number; working_days: number[]; time_zone: string };
	takes: { countries: string[]; segments: string[]; list_ids: string[] };
}): string {
	const parts = [`${r.day.target} a day`, daysText(r.day.working_days), r.day.time_zone];
	if (r.takes.countries.length) parts.push(`takes ${r.takes.countries.join(', ')}`);
	if (r.takes.segments.length) parts.push(`segments ${r.takes.segments.join(', ')}`);
	if (r.takes.list_ids.length) parts.push(r.takes.list_ids.length === 1 ? '1 list' : `${r.takes.list_ids.length} lists`);
	return parts.join(' · ');
}

/** ISO 3166-1 two-letter codes, plus Kosovo (XK), for the "only takes leads from" picker. */
const COUNTRY_CODES = `AD AE AF AG AI AL AM AO AQ AR AS AT AU AW AX AZ BA BB BD BE BF BG BH BI BJ BL BM BN BO BQ BR BS BT
BV BW BY BZ CA CC CD CF CG CH CI CK CL CM CN CO CR CU CV CW CX CY CZ DE DJ DK DM DO DZ EC EE EG EH ER ES ET FI FJ FK FM
FO FR GA GB GD GE GF GG GH GI GL GM GN GP GQ GR GS GT GU GW GY HK HM HN HR HT HU ID IE IL IM IN IO IQ IR IS IT JE JM JO
JP KE KG KH KI KM KN KP KR KW KY KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MF MG MH MK ML MM MN MO MP MQ MR MS MT
MU MV MW MX MY MZ NA NC NE NF NG NI NL NO NP NR NU NZ OM PA PE PF PG PH PK PL PM PN PR PS PT PW PY QA RE RO RS RU RW SA
SB SC SD SE SG SH SI SJ SK SL SM SN SO SR SS ST SV SX SY SZ TC TD TF TG TH TJ TK TL TM TN TO TR TT TV TW TZ UA UG UM US
UY UZ VA VC VE VG VI VN VU WF WS XK YE YT ZA ZM ZW`.split(/\s+/);

/** Short names people type that are not the code; shown after it in the hint, which is searched. */
const COUNTRY_ALIASES: Record<string, string> = { GB: 'UK', AE: 'UAE', US: 'USA' };

/**
 * The countries to pick from, by name, with the code as the hint so typing "IN" finds India.
 * A saved code that is not in the list is kept, so saving never drops it.
 */
export function countryChoices(saved: string[] = []): { value: string; label: string; hint: string }[] {
	let names: Intl.DisplayNames | null = null;
	try {
		names = new Intl.DisplayNames(['en-GB'], { type: 'region' });
	} catch {
		names = null;
	}
	const name = (c: string) => {
		try {
			return names?.of(c) ?? c;
		} catch {
			return c;
		}
	};
	return [...new Set([...COUNTRY_CODES, ...saved.map((c) => c.toUpperCase())])]
		.map((value) => ({ value, label: name(value), hint: COUNTRY_ALIASES[value] ? `${value} · ${COUNTRY_ALIASES[value]}` : value }))
		.sort((a, b) => a.label.localeCompare(b.label));
}
