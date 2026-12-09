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

/** The zones to choose from: every zone the browser knows, India and the person's own included. */
export function zoneOptions(current: string | null | undefined): Option[] {
	return zoneNames(current ?? 'Asia/Kolkata', null).map((z) => ({ value: z, label: z }));
}
