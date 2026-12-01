/** Where the portal shows its help documents (Plan 8). */

/** "Correcting a decision recorded by mistake": for Admins (`audit.view`) and the people who
 *  record decisions for clients (`client_decision.record`) (gate P-1). */
export const CORRECTION_HELP = '/help/correcting-recorded-decisions';

/** Whether a studio person may open the correction document. */
export function canReadCorrectionHelp(studioCaps: readonly string[] | null | undefined): boolean {
	return !!studioCaps && (studioCaps.includes('client_decision.record') || studioCaps.includes('audit.view'));
}
