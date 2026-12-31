/** Cancel the booked meeting after a status was saved ("Cancel the meeting and tell the client"):
 *  the meeting line's own call and sentences. */
import { sendJson } from '$lib/api/client';
import { messageOf, type Mutator } from '$lib/ui/mutate.svelte';
import { toast } from '$lib/ui/toast.svelte';
import { CALENDAR_NOT_CONNECTED } from '../google/book-meeting';
import { WHY_NOT } from '../google/composer';

export async function cancelMeeting(mutator: Mutator, id: string): Promise<void> {
	const r = await mutator.run(() => sendJson(fetch, 'DELETE', `/api/sales/meetings/${id}`), {
		done: 'Meeting cancelled',
		messages: { ...WHY_NOT, not_your_calendar: 'Only the rep whose calendar it is on can change it.', calendar_not_connected: CALENDAR_NOT_CONNECTED }
	});
	if (r.status !== 'ok') toast(`Status saved, but the meeting is not cancelled. ${messageOf(r, { confirmed: true })} Cancel it from the meeting line.`, 'error');
}
