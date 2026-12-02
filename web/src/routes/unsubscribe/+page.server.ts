import { api } from '$lib/api/client';
import { fail } from '@sveltejs/kit';
import type { Actions, PageServerLoad } from './$types';

/** Words for the categories people can stop by email. Anything else reads as "these emails". */
const CATEGORY_WORDS: Record<string, string> = {
	reviews: 'review',
	plans_dates: 'plan and date',
	rounds: 'feedback round',
	delivery: 'delivery',
	recorded_for_you: 'recorded decision',
	studio_notes: 'studio note',
	reminders: 'reminder',
	progress: 'progress',
	feedback: 'feedback',
	client_answers: 'client answer',
	my_work: 'my work',
	team_recorded: 'team recorded decision',
	client_delays: 'client delay',
	clashes: 'double-booking',
	digest: 'daily summary'
};

const PARAMS = ['u', 'c', 'ch', 't'] as const;

/** The one-click unsubscribe page: no sign-in, and it never signs anyone in. The link carries a
 *  signed token; the page only asks "stop these emails?" and the button posts the same values to
 *  the API, which checks the token. */
export const load: PageServerLoad = async ({ url, fetch }) => {
	const q = Object.fromEntries(PARAMS.map((k) => [k, url.searchParams.get(k) ?? '']));
	let valid = PARAMS.every((k) => q[k].length > 0) && q.ch === 'email';
	// CLIENT-11: a tampered or old token is told so now, not after the button (the API's GET only
	// checks the signature: it changes nothing).
	if (valid) {
		try {
			const check = await api(fetch, `/api/notify/unsubscribe?${new URLSearchParams(q)}`, { redirect: 'manual' });
			valid = check.status >= 300 && check.status < 400;
		} catch {
			valid = true; // The API did not answer: the button still checks it.
		}
	}
	return { valid, category: CATEGORY_WORDS[q.c] ?? null };
};

export const actions: Actions = {
	default: async ({ request, fetch }) => {
		const form = await request.formData();
		const params = new URLSearchParams();
		for (const k of PARAMS) params.set(k, String(form.get(k) ?? ''));
		const res = await api(fetch, `/api/notify/unsubscribe?${params}`, { method: 'POST' });
		if (res.status === 204) return { done: true };
		return fail(404, { done: false });
	}
};
