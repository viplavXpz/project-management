/**
 * Changing what the client was shown: a sent plan goes back to draft, a confirmed plan reopens. The
 * person is told before it is saved; nothing is asked when the client sees none of it.
 */
import { confirmAction } from '$lib/ui/confirm.svelte';

const SENT = {
	edit: 'The client sees this milestone. Saving takes the plan back to Draft: the client can no longer confirm it, and you need to send it again.',
	add: 'The client sees this milestone. Adding it takes the plan back to Draft: the client can no longer confirm it, and you need to send it again.',
	move: 'The client sees this order. Saving it takes the plan back to Draft: the client can no longer confirm it, and you need to send it again.',
	table: 'The client sees these milestones. Saving takes the plan back to Draft: the client can no longer confirm it, and you need to send it again.'
};

export interface PlanChange {
	what: keyof typeof SENT;
	/** Something the client sees changes. */
	shown: boolean;
	/** A milestone joins or leaves what the client confirmed. */
	joins?: boolean;
}

/** Whether `askPlanChange` has a question for this change. */
export const changesPlan = (planStatus: string, c: PlanChange): boolean =>
	(planStatus === 'sent' && c.shown) || (planStatus === 'confirmed' && !!c.joins);

/** True when there is nothing to ask or the person agreed. */
export async function askPlanChange(planStatus: string, c: PlanChange): Promise<boolean> {
	if (!changesPlan(planStatus, c)) return true;
	const verb = c.what === 'add' ? 'Add' : 'Save';
	return planStatus === 'sent'
		? confirmAction({ title: 'Change the plan sent to the client?', body: SENT[c.what], confirmLabel: `${verb} and withdraw plan` })
		: confirmAction({
				title: 'Change the confirmed plan?',
				body:
					c.what === 'add'
						? 'This milestone joins the plan the client confirmed. The plan reopens and needs sending to the client again.'
						: 'This milestone joins or leaves the plan the client confirmed. The plan reopens and needs sending to the client again.',
				confirmLabel: `${verb} and reopen plan`
			});
}
