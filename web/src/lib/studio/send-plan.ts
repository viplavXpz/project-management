/**
 * Sending the plan (or its update) to the client, from the home row and the project page. The
 * question lists exactly the dates the client will be asked to confirm, and says who is told how.
 */
import { api, sendJson } from '$lib/api/client';
import { NOTICE_TEXT, NOTICE_TEXT_PLAIN } from '$lib/admin/errors';
import { formatDay } from '$lib/format';
import { loadReach, loadSending, planTold } from '$lib/notify/sending';
import type { SendResult, StudioMilestone } from '$lib/project/types';
import { dueOf, planProblem } from '$lib/said/said';
import { confirmAction } from '$lib/ui/confirm.svelte';
import { messageOf, NETWORK_ERROR, type Mutator } from '$lib/ui/mutate.svelte';

type PlanRow = Pick<StudioMilestone, 'name' | 'kind' | 'agreed_date' | 'planned_end' | 'dates_placeholder'>;

export interface SendPlanOptions {
	projectId: string;
	mutator: Mutator;
	/** This person may invite: invited people get their invitation again, with the plan in it. */
	canInvite: boolean;
	canRecord: boolean;
	/** The plan waits for the client already. */
	again?: boolean;
	/** The page's milestones; without them they are read (the home row). */
	milestones?: PlanRow[];
}

export interface SendPlanOutcome {
	/** What the server answered; null when it was not sent. */
	sent: SendResult | null;
	/** Why not; '' when the person went back. */
	message: string;
}

/** "Hero film: Sat 19 Dec 2026 is not a working day." */
export const dayOffLines = (warnings: SendResult['warnings']): string[] =>
	warnings.map((w) => `${w.name}: ${formatDay(w.date)} is ${w.reason === 'holiday' ? 'a holiday' : 'not a working day'}.`);

export async function sendPlan(o: SendPlanOptions): Promise<SendPlanOutcome> {
	if (o.mutator.busy) return { sent: null, message: '' };
	const base = `/api/projects/${o.projectId}`;
	const [sending, reach] = await Promise.all([loadSending(), loadReach(o.projectId)]);
	let milestones = o.milestones;
	if (!milestones) {
		try {
			const res = await api(fetch, `${base}/milestones`);
			if (!res.ok) throw new Error();
			milestones = (await res.json()) as StudioMilestone[];
		} catch {
			return { sent: null, message: NETWORK_ERROR };
		}
	}
	const problem = planProblem(milestones, 'send');
	if (problem) return { sent: null, message: problem };
	const ok = await confirmAction({
		title: o.again ? 'Send the plan again?' : 'Send the plan to the client?',
		body: 'The client will be asked to confirm these dates:',
		items: milestones.filter((m) => m.kind !== 'internal').map((m) => `${m.name}: ${formatDay(dueOf(m))}`),
		after: `Once they confirm, moving a date later needs their approval. ${planTold(sending, reach, o.canInvite)}`,
		confirmLabel: 'Send plan'
	});
	if (!ok) return { sent: null, message: '' };
	const nobody = (o.canRecord ? NOTICE_TEXT : NOTICE_TEXT_PLAIN).no_client_confirmer;
	const result = await o.mutator.run<SendResult>(() => sendJson(fetch, 'POST', `${base}/plan/send`), {
		done: (d) => {
			const told = d?.notices?.includes('no_client_confirmer') ? nobody : planTold(sending, reach, o.canInvite, d?.invited ?? []);
			return ['Plan sent.', told, ...dayOffLines(d?.warnings ?? [])].join(' ');
		}
	});
	return { sent: result.status === 'ok' ? result.data : null, message: messageOf(result, { confirmed: true }) };
}
