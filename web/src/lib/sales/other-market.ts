/**
 * Giving leads to an SDR of the other market, or one with no market yet (22 Dec 2026): the server
 * answers `409 other_market` with its question ("This lead is International. Give it to Simran
 * (India)?"), the screen asks it, and on "Give it" sends the same request again with
 * `other_market_ok`. Nothing moves on "no".
 */
import { confirmAction } from '$lib/ui/confirm.svelte';

/** The server's question in a `409 other_market` answer, or null for any other answer. */
export async function otherMarketAsked(res: Response | null | undefined): Promise<string | null> {
	if (!res || res.status !== 409) return null;
	const body = (await res.clone().json().catch(() => null)) as { code?: string; error?: string; message?: string } | null;
	const code = body?.code ?? body?.error;
	return code === 'other_market' && body?.message ? body.message : null;
}

/** Ask the server's question; true on "Give it". */
export function giveAnyway(question: string): Promise<boolean> {
	return confirmAction({ title: question, confirmLabel: 'Give it', confirmTestid: 'other-market-give' });
}

/** A template marked for one market while the follow-up or a meeting reminder uses it: the
 *  server's `422 template_in_use` sentence (said beside the market choice), else null. */
export async function templateInUse(res: Response | null | undefined): Promise<string | null> {
	if (!res || res.status !== 422) return null;
	const body = (await res.clone().json().catch(() => null)) as { error?: string; code?: string; message?: string; setting?: string } | null;
	if ((body?.error ?? body?.code) !== 'template_in_use') return null;
	if (body?.message) return body.message;
	return body?.setting === 'meeting_reminders'
		? 'A meeting reminder uses this template: it must stay for both markets.'
		: 'The follow-up uses this template: it must stay for both markets.';
}
