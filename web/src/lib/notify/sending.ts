/**
 * Whether the portal really sends notifications (STUDIO-3). The text a studio person reads
 * about "is the client told?" must follow the sending configuration (`NOTIFY_EMAIL`,
 * `NOTIFY_WHATSAPP`), as the settings page already does, so it never says "nothing notifies
 * them" while mail is going out, nor promises mail while nothing is sent.
 */

export interface Sending {
	email: boolean;
	whatsapp: boolean;
}

let cached: Promise<Sending | null> | null = null;

/** The sending switches, read once per page load from the caller's own notification settings. A
 *  failed read is `null` (unknown): the words then stay on the safe side (the link is sent by hand). */
export function loadSending(f: typeof fetch = fetch): Promise<Sending | null> {
	cached ??= (async () => {
		try {
			// Loaded on use: the words below stay importable (and testable) without the client.
			const { api } = await import('$lib/api/client');
			const res = await api(f, '/api/me/notify');
			if (!res.ok) return null;
			const s = (await res.json()) as { email_live?: boolean; whatsapp_live?: boolean };
			return { email: s.email_live !== false, whatsapp: s.whatsapp_live !== false };
		} catch {
			return null;
		}
	})();
	return cached;
}

/** Who among the client's people the portal can reach. Invited (or expired) people who have not
 *  signed in get no message (the notifier skips them), so the words must say so. */
export interface Reach {
	active: number;
	/** Names of invited people who have not signed in yet. */
	waiting: string[];
	/** Which channels the active people have at all (left out: not known, the switches decide). */
	channels?: Sending;
	/** Active people for whom it is night (21:00 to 9:00): messages wait until 9:00 their time. */
	asleep?: string[];
}

export interface ReachPerson {
	name: string;
	status: string;
	told?: { email: boolean; whatsapp: boolean; quiet: boolean } | null;
}

export function reachOf(people: ReachPerson[]): Reach {
	const active = people.filter((p) => p.status === 'active');
	const known = active.filter((p) => p.told);
	const out: Reach = {
		active: active.length,
		waiting: people.filter((p) => p.status === 'invited' || p.status === 'expired').map((p) => p.name)
	};
	if (known.length > 0) {
		out.channels = { email: known.some((p) => p.told!.email), whatsapp: known.some((p) => p.told!.whatsapp) };
		out.asleep = known.filter((p) => p.told!.quiet && (p.told!.email || p.told!.whatsapp)).map((p) => p.name);
	}
	return out;
}

/** The studio's sending switches, less the channels nobody at the client has. */
function used(s: Sending | null, r: Reach | null | undefined): Sending | null {
	return s && r?.channels ? { email: s.email && r.channels.email, whatsapp: s.whatsapp && r.channels.whatsapp } : s;
}

/** " They are told at 9:00 their time.": at night messages wait for the morning. */
function whenTold(s: Sending | null, r: Reach | null | undefined): string {
	const asleep = r?.asleep ?? [];
	if (!anyChannel(s) || asleep.length === 0) return '';
	if (asleep.length === r!.active) return ' They are told at 9:00 their time.';
	return ` ${nameList(asleep)} ${asleep.length === 1 ? 'is' : 'are'} told at 9:00 their time.`;
}

const reachCache = new Map<string, { at: number; value: Promise<Reach | null> }>();

/** The client's people of one project, read once (kept 5 seconds, so an invitation sent a moment
 *  ago shows). `null` when the caller may not read them (403/404) or the read failed: the words
 *  then stay as they were. */
export function loadReach(project: string, f: typeof fetch = fetch): Promise<Reach | null> {
	const hit = reachCache.get(project);
	if (hit && Date.now() - hit.at < 5000) return hit.value;
	const value = (async () => {
		try {
			const { api } = await import('$lib/api/client');
			const res = await api(f, `/api/projects/${project}/people`);
			if (!res.ok) return null;
			const body = (await res.json()) as { people?: ReachPerson[] };
			return body.people ? reachOf(body.people) : null;
		} catch {
			return null;
		}
	})();
	reachCache.set(project, { at: Date.now(), value });
	return value;
}

/** "Maya", "Maya and Ben", "Maya, Ben and 2 more". */
function nameList(names: string[]): string {
	if (names.length <= 2) return names.join(' and ');
	return `${names[0]}, ${names[1]} and ${names.length - 2} more`;
}

/** Only invited people are reachable by nobody: the whole sentence is about them. */
const onlyWaiting = (r: Reach | null | undefined) => !!r && r.active === 0 && r.waiting.length > 0;

/** The people are known and there is no one to tell: the studio sends the link by hand. */
const nobody = (r: Reach | null | undefined) => !!r && r.active === 0 && r.waiting.length === 0;

function waitingOnly(r: Reach): string {
	const verb = r.waiting.length === 1 ? 'has' : 'have';
	return `${nameList(r.waiting)} ${verb} not signed in yet, so they get no message about this. Send them the link.`;
}

/** Added after the normal sentence when some people are active and some are still invited. */
function waitingToo(s: Sending | null, r: Reach | null | undefined): string {
	if (!r || r.active === 0 || r.waiting.length === 0 || !anyChannel(s)) return '';
	const one = r.waiting.length === 1;
	return ` ${nameList(r.waiting)} ${one ? 'has' : 'have'} not signed in yet and ${one ? 'gets' : 'get'} no message.`;
}

export const NOT_NOTIFIED = 'The client isn’t notified automatically yet. Send them the link.';

/** "The client is notified by email and WhatsApp.", or the old words when nothing is sent. */
export function clientNotified(switches: Sending | null, reach?: Reach | null): string {
	const s = used(switches, reach);
	if (onlyWaiting(reach)) return waitingOnly(reach!);
	if (nobody(reach)) return NOT_NOTIFIED;
	let t = NOT_NOTIFIED;
	if (s?.email && s.whatsapp) t = 'The client is notified by email and WhatsApp.';
	else if (s?.email) t = 'The client is notified by email.';
	else if (s?.whatsapp) t = 'The client is notified on WhatsApp.';
	return t + whenTold(s, reach) + waitingToo(s, reach);
}

/** Whether the client is told by the portal at all. */
export const anyChannel = (s: Sending | null) => !!s && (s.email || s.whatsapp);

/** Who was invited and has not signed in: the answer of `POST …/plan/send`. */
export interface InvitedWithPlan {
	name: string;
	sent: boolean;
}

/**
 * For sending the plan: invited people get their invitation again with the plan in it (it does not
 * depend on the notification switches). Before sending (`invited` left out) it says what will
 * happen, after sending what did. `canInvite` false: the sender may not invite, so nothing goes.
 */
export function planTold(
	s: Sending | null,
	reach: Reach | null | undefined,
	canInvite: boolean,
	invited?: InvitedWithPlan[]
): string {
	if (!canInvite) return planNotified(s, reach);
	const going = invited ? invited.filter((i) => i.sent).map((i) => i.name) : (reach?.waiting ?? []);
	const full = (invited ?? []).filter((i) => !i.sent).map((i) => i.name);
	const parts: string[] = [];
	if (going.length > 0) {
		const verb = going.length === 1 ? 'has' : 'have';
		parts.push(
			`${nameList(going)} ${verb} not signed in yet: the invitation ${invited ? 'went' : 'goes'} to them with the plan in it.`
		);
	}
	if (full.length > 0) {
		parts.push(`No more invitation messages can go to ${nameList(full)} today. Send them the link.`);
	}
	// The people who signed in, unless the invited ones are all there is.
	if (parts.length === 0 || !reach || reach.active > 0) {
		parts.unshift(planNotified(s, reach && { ...reach, waiting: [] }));
	}
	return parts.join(' ');
}

/** For a plan or a date-change request: what the studio still has to do by hand, if anything. */
export function planNotified(switches: Sending | null, reach?: Reach | null): string {
	const s = used(switches, reach);
	if (onlyWaiting(reach)) return waitingOnly(reach!);
	if (nobody(reach)) return 'Nothing notifies them yet: let them know on WhatsApp.';
	let t = 'Nothing notifies them yet: let them know on WhatsApp.';
	if (s?.email && s.whatsapp) t = 'They are notified by email and WhatsApp.';
	else if (s?.email) t = 'They are notified by email.';
	else if (s?.whatsapp) t = 'They are notified on WhatsApp.';
	return t + whenTold(s, reach) + waitingToo(s, reach);
}
