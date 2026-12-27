/**
 * Changing what the client was shown: a sent plan goes back to draft, a confirmed plan reopens. The
 * person is told before it is saved; nothing is asked when the client sees none of it.
 */
import { page } from '$app/state';
import { confirmAction } from '$lib/ui/confirm.svelte';
import { toast } from '$lib/ui/toast.svelte';
import { changesPlan, leadOnlyText, type PlanChange, type PlanReader } from './plan-lead';

export { changesPlan, leadOnlyText, type PlanChange, type PlanReader };

const SENT = {
	edit: 'The client sees this milestone. Saving takes the plan back to Draft: the client can no longer confirm it, and you need to send it again.',
	add: 'The client sees this milestone. Adding it takes the plan back to Draft: the client can no longer confirm it, and you need to send it again.',
	move: 'The client sees this order. Saving it takes the plan back to Draft: the client can no longer confirm it, and you need to send it again.',
	table: 'The client sees these milestones. Saving takes the plan back to Draft: the client can no longer confirm it, and you need to send it again.'
};

/** The reader as the project page knows them: `plan.send` on the project is the Lead's (B16).
 *  Off a project page nothing is known, and the server decides. */
function reader(): PlanReader {
	const d = (page.data ?? {}) as { can?: unknown; overview?: { lead?: { name?: string } | null } };
	const can = Array.isArray(d.can) ? (d.can as string[]) : null;
	return { leads: !can || can.includes('plan.send'), lead: d.overview?.lead?.name ?? null };
}

/** True when there is nothing to ask or the person agreed. A reader who may not change what the
 *  client was shown is told whom to ask, and nothing is saved. */
export async function askPlanChange(planStatus: string, c: PlanChange): Promise<boolean> {
	if (!changesPlan(planStatus, c)) return true;
	const why = leadOnlyText(planStatus, c, reader());
	if (why) {
		toast(why, 'error');
		return false;
	}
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
