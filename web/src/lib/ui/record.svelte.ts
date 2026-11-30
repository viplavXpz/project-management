/**
 * Record a client decision made outside the portal (Plan 3B). `await recordDecision({...})` opens
 * the dialog; the dialog stays open while the caller's `submit` sends the agreement, and closes
 * only when it succeeds (or is refused as out of date: then the page itself says so). A refusal
 * that is the person's to fix (a bad date, a missing item) is shown inside the dialog, so what
 * they typed is never lost (P-10). One dialog serves the whole app (`RecordDecisionHost.svelte`
 * in the root layout).
 */
import type { AgreementBody } from '$lib/project/types';
import { isStale, messageOf, type MutateResult } from './mutate.svelte';

/** How a `submit` ended: saved, or refused (`keepOpen`: the person fixes it in the dialog). */
export type RecordOutcome = { done: true } | { done: false; message: string; keepOpen: boolean };

export interface RecordRequest {
	title: string;
	/** What is being recorded ("The client confirms plan v2 with these dates:"). */
	summary: string;
	/** Optional list shown under the summary (for example the dates being confirmed). */
	items?: string[];
	confirmLabel: string;
	/** The earliest day they may have agreed (the project's creation day minus a year), when known. */
	min?: string;
	/** Sends the agreement. The dialog waits for it. */
	submit: (agreement: AgreementBody) => Promise<RecordOutcome>;
}

interface Pending extends RecordRequest {
	resolve: () => void;
}

export const recordState = $state<{ current: Pending | null }>({ current: null });

/** Opens the dialog; resolves once it has closed (saved, cancelled or refused as out of date). */
export function recordDecision(request: RecordRequest): Promise<void> {
	return new Promise((resolve) => {
		recordState.current?.resolve();
		recordState.current = { ...request, resolve };
	});
}

/**
 * The outcome of a `mutator.run` for the dialog. A stale refusal (the page reloaded) closes the
 * dialog, and the caller shows the message on the page; any other refusal keeps it open.
 */
export function outcomeOf(result: MutateResult): RecordOutcome {
	if (result.status === 'ok') return { done: true };
	const stale = result.status === 'error' && !!result.res && isStale(result.res.status, result.code);
	return { done: false, message: messageOf(result, { confirmed: true }), keepOpen: !stale };
}

export * from './record-rules';
