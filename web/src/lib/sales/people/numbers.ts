/** Editing a person's numbers and time zone on the person page (design §6.1, §7.2). Pure, so it
 *  runs in the unit tests; `PersonHeader.svelte` draws it. */
import { zoneNames } from '$lib/notify/timezone';
import type { MenuEntry, Option } from '$lib/ui/types';
import type { PhoneRef } from '../types';

/** The editing entries under a number's menu: Make main (not on the main one), Correct, Remove. */
export function numberEditItems(
	phone: PhoneRef,
	run: { makeMain: (id: string) => void; correct: (id: string) => void; remove: (id: string) => void }
): (MenuEntry & { type?: 'item' })[] {
	return [
		...(phone.is_main ? [] : [{ label: 'Make main', onselect: () => run.makeMain(phone.id) }]),
		{ label: 'Correct the number…', onselect: () => run.correct(phone.id) },
		{ label: 'Remove the number…', onselect: () => run.remove(phone.id), danger: true }
	];
}

/** Beside the numbers, when the lead has numbers we hide (the owner, 23 Dec): landlines,
 *  toll-free and company numbers are kept so the lead is found by them, never shown or called.
 *  Short, so it never squeezes the name ([`HIDDEN_WHY`] is its tooltip). */
export function hiddenLine(hidden: number | null | undefined): string {
	if (!hidden) return '';
	return hidden === 1 ? '1 office number hidden' : `${hidden} office numbers hidden`;
}

/** Why they are hidden, in full. */
export const HIDDEN_WHY = 'Landline, toll-free and company numbers are hidden: they cannot be called.';

/** The statuses of a lead no rep has moved on yet (New, Fresh, No response): the only ones the
 *  server closes when their last number goes (`domain::sales::crm::numbers::UNTOUCHED`). */
export const UNTOUCHED = ['UNKNOWN', 'FU', 'NR'];

/** Where the lead stands, for what removing a number does to it. */
export interface RemoveContext {
	lane: string;
	/** The lead's status code. Left out (not known yet): taken as untouched, so the warning is
	 *  never missing where it would close. */
	status?: string | null;
	/** Someone who rang us, not yet a lead. */
	unknownCaller?: boolean;
	/** "waiting" while Apollo's numbers are on their way. */
	apolloNumber?: string | null;
}

/** What "Remove the number…" asks. Removing the last number we can show closes an untouched open
 *  lead as No number found (the owner, 23 Dec), so the question says so first; as the server
 *  rules, a lead a rep moved on (CB, MB, FP, DC, FOK...: round 2, 24 Dec), a lead in a meeting, a
 *  closed one, an unknown caller and one waiting for Apollo's numbers stay as they are. */
export function removeBody(id: string, phones: PhoneRef[], at: RemoveContext): string {
	const rest = phones.filter((p) => p.id !== id);
	const untouched = at.status == null || UNTOUCHED.includes(at.status);
	const closes = untouched && at.lane === 'working' && !at.unknownCaller && at.apolloNumber !== 'waiting';
	if (rest.length === 0 && closes) {
		return 'This closes the lead: it is the lead’s last number, so the lead closes as No number found. Calls already made keep it.';
	}
	const wasMain = phones.find((p) => p.id === id)?.is_main;
	return wasMain && rest.length > 0 ? 'Another number becomes the main one.' : 'Calls already made keep it.';
}

/** The zones to choose from: every zone the browser knows, India and the person's own included. */
export function zoneOptions(current: string | null | undefined): Option[] {
	return zoneNames(current ?? 'Asia/Kolkata', null).map((z) => ({ value: z, label: z }));
}
