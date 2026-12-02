/**
 * The review of each milestone as one sentence for the studio's "Review rounds", and the due line of
 * the review room. A recorded approval says how, when and who added it. (Clients: `client/words.ts`.)
 */
import type { components } from '$lib/api/schema';
import { IST_DEADLINE, istToday } from '$lib/format';
import { dayText, viaPhrase } from './history';
import { dueLine } from '$lib/review/vocabulary';

type S = components['schemas'];
export type ReviewStudio = S['MilestoneReviewStudio'];
export type ReviewStateStudio = S['ReviewStateStudio'];

const WEEKDAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** A calendar day (`YYYY-MM-DD`) as "Tue 2 Dec", with no time zone involved. */
export function shortDay(day: string): string {
	const [y, m, d] = day.split('-').map(Number);
	if (!y || !m || !d) return day;
	const wd = new Date(Date.UTC(y, m - 1, d)).getUTCDay();
	return `${WEEKDAYS[wd]} ${d} ${MONTHS[m - 1]}`;
}

export interface ReviewLine {
	text: string;
	detail?: string;
	/** `warn` for a late client or an extra round waiting; `good` once approved. */
	tone: 'neutral' | 'warn' | 'good';
}

function line(text: string, tone: ReviewLine['tone'], detail?: string): ReviewLine {
	return detail ? { text, detail, tone } : { text, tone };
}

function quoted(text: string | null | undefined): string | undefined {
	const t = text?.trim();
	return t ? `“${t}”` : undefined;
}

/** The review of a milestone for the studio, in one sentence. */
export function reviewLine(m: ReviewStudio, today: string): ReviewLine {
	switch (m.state) {
		case 'with_client': {
			// Gate P-8 / C-6: a reopened review is the client's again until it is approved again.
			if (m.reopened) {
				const on = m.reopened_at ? ` ${dayText(istToday(new Date(m.reopened_at)), today)}` : '';
				return line(`Reopened${on}, with the client again`, 'neutral', quoted(m.reopen_reason));
			}
			const since = m.with_client_since ? `With client since ${shortDay(m.with_client_since)}` : 'With client';
			const days = m.client_overdue_days ?? 0;
			if (days > 0) return line(`${since}, ${days} ${days === 1 ? 'day' : 'days'} late`, 'warn');
			return line(m.feedback_due_on ? `${since}, feedback due ${shortDay(m.feedback_due_on)} (${IST_DEADLINE})` : since, 'neutral');
		}
		case 'with_studio':
			return line(`Changes requested${m.last_round ? ` (round ${m.last_round})` : ''}`, 'neutral');
		case 'extra_pending':
			return line('The client asks for an extra round', 'warn');
		case 'approved': {
			const on = m.approved_on ? dayText(m.approved_on, today) : '';
			const ob = m.approved_on_behalf;
			if (!ob) return line(on ? `Approved ${on}` : 'Approved', 'good');
			const by = ob.recorded_by?.name ?? 'the studio';
			return line(`Approved ${viaPhrase(ob.via)}, ${dayText(ob.agreed_on, today)}. Added by ${by}`, 'good', quoted(ob.note));
		}
		default:
			return line('Nothing shared for review yet', 'neutral');
	}
}

/**
 * P-10: the review page's feedback due line ("Feedback due Tue 8 Dec", "Feedback was due …") for
 * both audiences. Only while the version waits on the client, and only for the milestone's
 * current version; '' otherwise.
 */
export function versionDueLine(
	milestones: { current_version?: string | null; state: string; feedback_due_on?: string | null }[],
	versionId: string,
	today: string
): string {
	const m = milestones.find((x) => x.current_version === versionId && x.state === 'with_client');
	return m ? dueLine(m.feedback_due_on, today) : '';
}
