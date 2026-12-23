/**
 * Markets (owner's plan of 22 Dec 2026): India or International, on lists, leads, SDRs and
 * templates. The server keeps the two sides apart; these are the words and small rules the
 * screens share. Pure, so they run in the unit tests.
 */

export type Market = 'india' | 'international';
export type TemplateMarket = Market | 'both';

export const MARKETS: Market[] = ['india', 'international'];

/** "India", "International". */
export function marketLabel(m: Market | null | undefined): string {
	if (m === 'india') return 'India';
	if (m === 'international') return 'International';
	return 'No market';
}

/** "India", "International", "Both". */
export function templateMarketLabel(m: TemplateMarket | null | undefined): string {
	return m === 'india' || m === 'international' ? marketLabel(m) : 'Both';
}

/** The choices of a market picker. */
export function marketOptions(): { value: Market; label: string }[] {
	return MARKETS.map((value) => ({ value, label: marketLabel(value) }));
}

/** The choices of a template's market picker. */
export function templateMarketOptions(): { value: TemplateMarket; label: string }[] {
	return [
		{ value: 'both', label: 'Both' },
		{ value: 'india', label: 'India' },
		{ value: 'international', label: 'International' }
	];
}

/** A country code's market: India for IN, International for any other. */
export function marketOfCountry(code: string): Market {
	return code.trim().toUpperCase() === 'IN' ? 'india' : 'international';
}

/** A number's market: India for +91, International for any other. */
export function marketOfPhone(e164: string): Market {
	return e164.trim().startsWith('+91') ? 'india' : 'international';
}

/** Lead preferences narrow only within the SDR's market: the countries it may offer. */
export function countriesFor<T extends { value: string }>(market: Market | null | undefined, choices: T[]): T[] {
	if (!market) return choices;
	return choices.filter((c) => marketOfCountry(c.value) === market);
}

/** A rep as a picker shows them. */
export interface MarketRep {
	user_id: string;
	name: string;
	market?: Market | null;
	is_lead?: boolean;
}

/** An SDR (not the sales manager or an Admin) whose market is not set yet: they take no lead. */
function noMarketYet(r: MarketRep): boolean {
	return r.is_lead === false && !r.market;
}

/** "Ravi Rep · India", "Mo Rep · no market yet"; the sales manager and Admins have no market
 *  shown. */
export function repWithMarket(r: MarketRep): string {
	if (r.market && !r.is_lead) return `${r.name} · ${marketLabel(r.market)}`;
	return noMarketYet(r) ? `${r.name} · no market yet` : r.name;
}

/** Where a picker lists `r` for leads of `market`: 0 that market's SDRs, 1 the sales manager and
 *  Admins, 2 the other market's SDRs, 3 SDRs with no market yet. */
function marketRank(r: MarketRep, market: Market | null | undefined): number {
	if (r.is_lead) return 1;
	if (!r.market) return noMarketYet(r) ? 3 : 1;
	return !market || r.market === market ? 0 : 2;
}

/** The SDR picker for leads of `market`: that market's SDRs first, then the sales manager and
 *  Admins (who take any lead), then the other market's SDRs; each with their market. */
export function repsForMarket<T extends MarketRep>(reps: T[], market: Market | null | undefined): T[] {
	return [...reps].sort((a, b) => marketRank(a, market) - marketRank(b, market) || a.name.localeCompare(b.name));
}

/** The SDR choices of a picker (value: the user id) labelled with each SDR's market, "Rina Rep ·
 *  International". With `market` (one lead's), that market's SDRs come first, then the sales
 *  manager and Admins, then the other market's (`repsForMarket`); the order is kept otherwise. */
export function ownerOptions<O extends { value: string; label: string }>(options: O[], reps: MarketRep[], market?: Market | null): O[] {
	const byId = new Map(reps.map((r) => [r.user_id, r]));
	const labelled = options.map((o) => {
		const r = byId.get(o.value);
		return r ? { ...o, label: repWithMarket({ ...r, name: o.label }) } : o;
	});
	if (market === undefined) return labelled;
	const rank = (o: O) => {
		const r = byId.get(o.value);
		return r ? marketRank(r, market) : 1;
	};
	return labelled.map((o, i) => ({ o, i, k: rank(options[i]) })).sort((a, b) => a.k - b.k || a.i - b.i).map((x) => x.o);
}

/** Giving a lead of `leadMarket` to `rep` needs the confirm: an SDR of the other market, or one
 *  with no market yet. */
export function needsMarketConfirm(rep: MarketRep | null | undefined, leadMarket: Market | null | undefined): boolean {
	if (!rep || !leadMarket || rep.is_lead) return false;
	return rep.market ? rep.market !== leadMarket : noMarketYet(rep);
}

/** "This lead is International. Give it to Simran (India)?", "… Give it to Mo (no market yet)?"
 *  (the server's words for many). */
export function otherMarketQuestion(rep: MarketRep, leadMarket: Market): string {
	return `This lead is ${marketLabel(leadMarket)}. Give it to ${rep.name} (${rep.market ? marketLabel(rep.market) : 'no market yet'})?`;
}

/** Whether the browser can call this number: the countries browser calling is on for. A number
 *  it cannot call gets "Call with your phone". */
export function inBrowserCountries(e164: string, countries: string[]): boolean {
	const n = e164.replace(/[^\d+]/g, '');
	return countries.some((c) => {
		const code = c.trim().replace(/^\+/, '');
		return code !== '' && n.startsWith(`+${code}`);
	});
}

/** "+44 7400 123456" for reading out; the number as stored otherwise. */
export function dialText(e164: string): string {
	const m = /^\+(44|1|61|971|65)(\d+)$/.exec(e164);
	if (!m) return e164;
	const [, cc, rest] = m;
	return `+${cc} ${rest.replace(/(\d{3,4})(?=(\d{3})+$)/g, '$1 ').trim()}`;
}

/** Calling hours in the lead's own time (9:00 to 19:00). `hhmm` is their clock now ("04:30"). */
export function insideCallingHours(hhmm: string | null | undefined): boolean {
	if (!hhmm) return true;
	const [h, m] = hhmm.split(':').map(Number);
	const mins = h * 60 + (m || 0);
	return mins >= 9 * 60 && mins < 19 * 60;
}

/** The Call button's warning outside calling hours: "It is 04:30 for Tom. Call anyway?" */
export function callingHoursWarning(name: string, hhmm: string): string {
	return `It is ${hhmm} for ${name}. Call anyway?`;
}

/** One market's part of a report that covers several SDRs. */
export interface ReportSection {
	label: string;
	rows: { label: string; dials: number; pickups: number; meetings: number }[];
	totals: { dials: number; pickups: number; meetings: number };
}

/** The sales manager's daily report on WhatsApp: a section per market, then the total line. */
export function teamReportText(
	day: string,
	sections: ReportSection[],
	total: { dials: number; pickups: number; meetings: number }
): string {
	const n = (k: number, one: string, many: string) => `${k} ${k === 1 ? one : many}`;
	const line = (label: string, t: { dials: number; pickups: number; meetings: number }) =>
		`${label}: ${n(t.dials, 'call', 'calls')}, ${t.pickups} answered, ${n(t.meetings, 'meeting', 'meetings')}`;
	const out = [`${day} Team report:`];
	for (const s of sections) {
		out.push('', `${s.label}`);
		for (const r of s.rows) out.push(line(r.label, r));
		out.push(line(`${s.label} total`, s.totals));
	}
	out.push('', line('Total', total));
	return out.join('\n');
}
