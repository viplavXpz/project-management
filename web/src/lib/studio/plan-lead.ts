/**
 * Whether a change touches what the client was shown, and (owner B23) whether this reader may make
 * it. No browser state here, so it is tested on its own.
 */

export interface PlanChange {
	what: 'edit' | 'add' | 'move' | 'table';
	/** Something the client sees changes. */
	shown: boolean;
	/** A milestone joins or leaves what the client confirmed. */
	joins?: boolean;
}

/** Whether `askPlanChange` has a question for this change. */
export const changesPlan = (planStatus: string, c: PlanChange): boolean =>
	(planStatus === 'sent' && c.shown) || (planStatus === 'confirmed' && !!c.joins);

/** Who is changing the plan: whether they lead the project, and its Lead's name. */
export interface PlanReader {
	leads: boolean;
	lead?: string | null;
}

/** Owner B23 (round 7, 5.4): taking back the plan the client has, or reopening one they
 *  confirmed, is the Lead's (the server answers `plan_sent_lead_only`). Why this reader may not
 *  make the change; '' when they may (a Lead, or a change the client never sees). */
export function leadOnlyText(planStatus: string, c: PlanChange, r: PlanReader): string {
	if (r.leads || !changesPlan(planStatus, c)) return '';
	return `Ask ${r.lead?.trim() || 'the project\u2019s Lead'}: this changes the plan the client has, so only they can save it.`;
}
