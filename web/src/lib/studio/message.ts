/**
 * "Copy message": a ready text for WhatsApp with the link to the thing itself. It sends nothing.
 * The link needs sign-in like every other; people who are signed out come back to it afterwards.
 */
import { rowDay } from '$lib/format';
import { versionName, type Thing } from './things';

/** Where the thing is, as the client opens it (addresses the invitations use too). */
export function thingPath(t: Thing): string {
	const base = `/projects/${t.project_id}`;
	if (t.kind === 'confirm_plan') return `${base}#plan`;
	if (t.kind === 'decide_date_change' && t.request_id) return `${base}#change-${t.request_id}`;
	if (t.version_id) return `${base}/versions/${t.version_id}`;
	return base;
}

/** Never a reproach: the client is told by when, not how late (a client reads this). */
export function messageFor(t: Thing, origin: string, today: string, waiting: readonly Thing[] = []): string {
	const project = t.project_name ?? 'your project';
	const by = t.due_on && t.due_on >= today ? ` by ${rowDay(t.due_on, today)}` : '';
	const link = `${origin}${thingPath(t)}`;
	switch (t.kind) {
		case 'confirm_plan':
			return `The ${t.plan_update ? 'new ' : ''}plan for ${project} is ready. Please confirm the dates${by}: ${link}`;
		case 'decide_date_change':
			return t.change_kind === 'move'
				? `${project}: can ${t.milestone_name} move from ${rowDay(t.from, today)} to ${rowDay(t.to, today)}? Please answer${by}: ${link}`
				: `${project}: we have a question about ${t.milestone_name}. Please answer${by}: ${link}`;
		case 'review':
			return `${project}: ${t.milestone_name}, ${versionName(t)}, is ready for you. Please send your comments or approve it${by}: ${link}`;
		case 'client_not_signed_in': {
			// What waits for them matters more than the invitation itself.
			const first = waiting.find((w) => w.project_id === t.project_id);
			const who = t.invited?.length === 1 ? `Hi ${t.invited[0].name}. ` : '';
			const what = first ? messageFor(first, origin, today) : `${project} is in our client portal: ${link}`;
			return `${who}${what}\nSign in with the email address or number we invited. You get a code, no password.`;
		}
		default:
			return `${project}: ${link}`;
	}
}
