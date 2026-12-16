/**
 * The words of the lead page's call brief (16 Dec 2026, design D): what the rep reads before
 * dialling, in three blocks (On this call, the person, the company). Pure, so it runs in the
 * unit tests; `LeadBrief.svelte` draws it. Dates and times are the app's one short form, 24-hour.
 */
import { dayAt, rowDay } from '$lib/format';
import { localTime } from './local-time';
import { shortWhen } from './timeline-words';
import type { CompanyProject, LastCall, LeadCompany, SentItem } from './types';

/** "+91 98201 44718" for an Indian mobile, "+1 415 555 0134" for North America; any other number
 *  as it is stored (never a wrong grouping). */
export function groupNumber(e164: string | null | undefined): string {
	const n = (e164 ?? '').trim();
	let m = /^\+91(\d{5})(\d{5})$/.exec(n);
	if (m) return `+91 ${m[1]} ${m[2]}`;
	m = /^\+1(\d{3})(\d{3})(\d{4})$/.exec(n);
	if (m) return `+1 ${m[1]} ${m[2]} ${m[3]}`;
	m = /^\+44(\d{4})(\d{6})$/.exec(n);
	if (m) return `+44 ${m[1]} ${m[2]}`;
	return n;
}

/** A moment in the brief's words: "today 17:40", "yesterday 17:40", "Tue 15 Dec, 15:52". */
export function whenWords(at: string, zone: string, now: Date = new Date()): string {
	const w = shortWhen(at, zone, now);
	return w.replace(/^Today /, 'today ').replace(/^Yesterday /, 'yesterday ');
}

/** "6 min", "45 s"; empty for nothing. */
export function talkText(seconds: number | null | undefined): string {
	if (seconds === null || seconds === undefined || seconds <= 0) return '';
	return seconds >= 60 ? `${Math.round(seconds / 60)} min` : `${seconds} s`;
}

/** A call's own result in words (as the calls' `RESULT_LABEL`; kept here so the unit tests need
 *  no API client). */
const RESULT_WORDS: Record<string, string> = {
	answered: 'Answered',
	no_answer: 'No answer',
	busy: 'Busy',
	declined: 'Declined',
	failed: 'Failed',
	missed: 'Missed'
};

/** How the newest call went: "Answered", "No answer", "Busy", "Missed call". */
export function callResultWord(c: Pick<LastCall, 'connected' | 'result' | 'direction'>): string {
	if (c.connected === true) return 'Answered';
	if (c.direction === 'in' && (c.result === 'missed' || c.result === null) && c.connected !== false) return 'Missed call';
	if (c.result && c.result !== 'answered' && RESULT_WORDS[c.result]) return RESULT_WORDS[c.result];
	if (c.connected === false) return 'No answer';
	return c.result === 'answered' ? 'Answered' : 'Call';
}

/** The brief's "Last call": the result, then when (and how long, when it was answered). */
export function lastCallLine(c: LastCall | null | undefined, zone: string, now: Date = new Date()): { result: string; when: string } | null {
	if (!c) return null;
	const result = callResultWord(c);
	const talk = result === 'Answered' ? talkText(c.talk_s) : '';
	const when = whenWords(c.at, zone, now);
	return { result, when: talk ? `${when}, ${talk}` : when };
}

/** "Apollo · list “Pune appliance brands” · added Fri 11 Dec": where the lead came from. */
export function cameFrom(
	p: { data_source?: string | null; list_name?: string | null; lead_category?: string | null; lead_date?: string | null; added_at?: string | null },
	zone: string,
	today?: string
): string {
	const added = p.lead_date ? rowDay(p.lead_date, today) : p.added_at ? dayAt(p.added_at, zone) : '';
	return [
		p.data_source?.trim() ?? '',
		p.list_name?.trim() ? `list “${p.list_name.trim()}”` : '',
		p.lead_category?.trim() ?? '',
		added ? `added ${added}` : ''
	]
		.filter(Boolean)
		.join(' · ');
}

/** One send in a few words: "Brochure by email Mon 14 Dec", "intro_reel on WhatsApp Tue 15 Dec". */
export function sentText(s: SentItem, zone: string, now: Date = new Date()): string {
	const day = dayAt(s.at, zone, now);
	const how = s.channel === 'whatsapp' ? 'on WhatsApp' : 'by email';
	if (s.channel === 'whatsapp') return `${s.what === 'Message' ? 'A message' : s.what} ${how} ${day}`;
	if (s.brochure) return `${s.what} ${how} ${day}`;
	return `Email ${s.what} ${day}`.replace('Email Email', 'Email');
}

/** The brief's "Sent" line: the newest sends, newest first; empty when nothing was sent. */
export function sentLine(sent: SentItem[] | null | undefined, zone: string, now: Date = new Date()): string {
	return (sent ?? []).map((s) => sentText(s, zone, now)).join(' · ');
}

/** "14:02 · same as you", "21:32 · 5 h 30 min ahead of you"; empty without a zone. */
export function localTimeLine(theirZone: string | null | undefined, myZone: string, now: Date = new Date()): string {
	const theirs = localTime(theirZone, now);
	if (!theirs) return '';
	const mine = localTime(myZone, now);
	const mins = (t: string) => Number(t.slice(0, 2)) * 60 + Number(t.slice(3, 5));
	if (!mine) return theirs;
	let gap = (mins(theirs) - mins(mine) + 1440) % 1440;
	if (gap > 720) gap -= 1440;
	if (Math.abs(gap) <= 1) return `${theirs} · same as you`;
	const a = Math.abs(gap);
	const h = Math.floor(a / 60);
	const m = a % 60;
	const text = [h ? `${h} h` : '', m ? `${m} min` : ''].filter(Boolean).join(' ');
	return `${theirs} · ${text} ${gap > 0 ? 'ahead of' : 'behind'} you`;
}

/** The three ways to reach a lead and whether each is allowed, with the reason when it is not. */
export function contactRules(p: {
	do_not_contact: boolean;
	whatsapp_opt_out: boolean;
	email_opt_out: boolean;
	email_bounced: boolean;
	email: string | null;
}): { label: string; ok: boolean; why: string }[] {
	const dnc = p.do_not_contact;
	const emailWhy = dnc ? 'do not contact' : p.email_opt_out ? 'asked for no email' : p.email_bounced ? 'email bounced' : !p.email ? 'no address' : '';
	return [
		{ label: 'Call', ok: !dnc, why: dnc ? 'do not contact' : '' },
		{ label: 'WhatsApp', ok: !dnc && !p.whatsapp_opt_out, why: dnc ? 'do not contact' : p.whatsapp_opt_out ? 'asked for no WhatsApp' : '' },
		{ label: 'Email', ok: emailWhy === '', why: emailWhy }
	];
}

/** "Mar 2026" for an instant. */
function monthYear(at: string, zone: string): string {
	const d = new Date(at);
	if (Number.isNaN(d.getTime())) return '';
	try {
		return new Intl.DateTimeFormat('en-GB', { month: 'short', year: 'numeric', timeZone: zone }).format(d);
	} catch {
		return '';
	}
}

/** "Client since Mar 2026", or "Prospect". */
export function clientLine(c: Pick<LeadCompany, 'client_since'>, zone: string): string {
	if (!c.client_since) return 'Prospect';
	const since = monthYear(c.client_since, zone);
	return since ? `Client since ${since}` : 'Client';
}

/** The industry: what someone typed (segment · sub-segment) first, else Apollo's. */
export function industryText(c: Pick<LeadCompany, 'segment' | 'sub_segment' | 'industry'>): string {
	const typed = [c.segment?.trim(), c.sub_segment?.trim()].filter(Boolean).join(' · ');
	return typed || (c.industry?.trim() ?? '');
}

/** A link only when it is a web address: `https://` added to a bare domain, anything else refused. */
export function webHref(url: string | null | undefined): string | null {
	const u = (url ?? '').trim();
	if (!u) return null;
	const withScheme = /^[a-z][a-z0-9+.-]*:/i.test(u) ? u : `https://${u}`;
	try {
		const parsed = new URL(withScheme);
		return parsed.protocol === 'https:' || parsed.protocol === 'http:' ? parsed.href : null;
	} catch {
		return null;
	}
}

/** "brightleaf.in": a site without its scheme, `www.` and trailing slash. */
export function siteText(url: string | null | undefined): string {
	return (url ?? '')
		.trim()
		.replace(/^[a-z]+:\/\//i, '')
		.replace(/^www\./i, '')
		.replace(/\/+$/, '');
}

/** "in/priyanair-brand", "company/brightleaf": a LinkedIn address by its path. */
export function linkedinText(url: string | null | undefined): string {
	const s = siteText(url);
	const m = /linkedin\.com\/(.+)$/i.exec(s);
	return m ? m[1] : s;
}

/** "Apr 2026" for a calendar day `YYYY-MM-DD`. */
function monthOfDay(day: string): string {
	const [y, m] = day.split('-').map(Number);
	if (!y || !m) return '';
	return new Date(Date.UTC(y, m - 1, 1)).toLocaleDateString('en-GB', { month: 'short', year: 'numeric', timeZone: 'UTC' });
}

/** "Mixer range launch film · delivered Apr 2026": one project as sales reads it. */
export function projectText(p: CompanyProject): string {
	if (p.state === 'delivered') {
		const on = p.delivery_on ? monthOfDay(p.delivery_on) : '';
		return `${p.name} · delivered${on ? ` ${on}` : ''}`;
	}
	return `${p.name} · ${p.state === 'in_production' ? 'in production' : 'setting up'}`;
}

/** The brief's "With us": the newest projects, and how many more. Empty for none. */
export function withUsLine(c: Pick<LeadCompany, 'projects' | 'project_count'>): string {
	const shown = c.projects.slice(0, 2).map((p) => projectText(p));
	const more = c.project_count - shown.length;
	return [...shown, more > 0 ? `${more} more` : ''].filter(Boolean).join(' · ');
}

/** A rep by their first name in a short row ("Ravi"). */
export function firstName(name: string | null | undefined): string {
	return (name ?? '').trim().split(/\s+/)[0] ?? '';
}
