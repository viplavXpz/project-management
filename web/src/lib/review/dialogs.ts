/**
 * The send and record dialogs' payloads and their exactness (D9): a dialog sends exactly the ids
 * it showed; when the server answers `409 batch_changed`, the dialog shows the current lists
 * again ("Your team changed the drafts; check the list again") and the next press sends those.
 * Pure functions, so they are tested without a browser.
 */
import type { AgreementBody } from '$lib/project/types';

/** What a dialog showed: the drafts (client) or logged comments (studio), and the checks. */
export interface BatchShown {
	comments: string[];
	/** Client: the "looks good" checks. Studio: the checkable addressed comments listed. */
	verdicts: string[];
}

function ticked(items: Record<string, boolean>): string[] {
	return Object.entries(items)
		.filter(([, on]) => on)
		.map(([id]) => id);
}

/** `POST …/send-feedback`. */
export function sendPayload(shown: BatchShown, approve: Record<string, boolean>) {
	return { drafts: [...shown.comments], verdicts: [...shown.verdicts], approve_items: ticked(approve) };
}

/** `POST …/record-feedback`: checks given for the client are "looks good" only (D16). */
export function recordPayload(
	shown: BatchShown,
	checks: Record<string, boolean>,
	approve: Record<string, boolean>,
	agreed: AgreementBody
) {
	return {
		logged: [...shown.comments],
		checkable: [...shown.verdicts],
		verdicts: shown.verdicts.filter((id) => checks[id]).map((id) => ({ comment_id: id, verified: true })),
		approve_items: ticked(approve),
		agreed
	};
}

/**
 * What a record-feedback press records (gate P-2): a `round` when logged comments are listed;
 * otherwise the client's `answer` of checks or item approvals only (no round, as the client's
 * own send of that shape); `nothing` when nothing is ticked.
 */
export function recordKind(
	shown: BatchShown,
	checks: Record<string, boolean>,
	approve: Record<string, boolean>
): 'round' | 'answer' | 'nothing' {
	if (shown.comments.length > 0) return 'round';
	const checked = shown.verdicts.some((id) => checks[id]);
	return checked || ticked(approve).length > 0 ? 'answer' : 'nothing';
}

/**
 * A "looks good" check in the send dialog. The comment's label already holds a colon
 * ("#4 · Riya: Make the cap darker"), so the line uses a dot, never a second colon (P-16, QA-8).
 */
export function checkedLine(label: string): string {
	return `Looks good · ${label}`;
}

/** An item's approve box: every box reads the same way; an item nobody commented on says so (QA-8). */
export function approveBoxLabel(name: string, commented: boolean): string {
	return commented ? name : `${name} (no comments yet)`;
}

/** The answer of a send, with the current lists when the batch changed. */
export interface BatchAnswer {
	res: Response;
	changed: BatchShown | null;
}

/**
 * Post a payload; on `409 batch_changed` read the current lists (`drafts`, or `logged` for a
 * recorded round). The response is returned unread otherwise (the caller's mutator reads it).
 */
export async function submitBatch(
	fetchFn: typeof fetch,
	url: string,
	payload: unknown,
	list: 'drafts' | 'logged'
): Promise<BatchAnswer> {
	const res = await fetchFn(url, {
		method: 'POST',
		headers: { 'content-type': 'application/json' },
		credentials: 'include',
		body: JSON.stringify(payload)
	});
	if (res.status !== 409) return { res, changed: null };
	try {
		const body = (await res.clone().json()) as Record<string, unknown>;
		if (body.error !== 'batch_changed') return { res, changed: null };
		const ids = (v: unknown) => (Array.isArray(v) ? v.map(String) : []);
		return { res, changed: { comments: ids(body[list]), verdicts: ids(body.verdicts) } };
	} catch {
		return { res, changed: null };
	}
}

// The generated shapes Slice B's components use (re-exported from `types.ts` once Slice A's
// review page has merged).
import type { components } from '$lib/api/schema';
type S = components['schemas'];
export type RoundPanelClient = S['RoundPanelClient'];
export type RoundPanelStudio = S['RoundPanelStudio'];
export type RoundPanel = RoundPanelClient | RoundPanelStudio;
export type RoundClient = S['RoundClient'];
export type RoundStudio = S['RoundStudio'];
export type RequestStudio = S['RequestStudio'];
export type RequestClient = S['RequestClient'];
export type AddressesView = S['AddressesView'];
export type SentAnswer = S['SentAnswer'];

/** A comment as a dialog lists it (the page's comment store knows the words). */
export interface ListedComment {
	id: string;
	/** "#4 · Riya: Make the cap darker" or "Draft · Riya: …". */
	label: string;
	/** The item it is on. */
	item: string;
	/** "Left out by Asha", for held-back drafts shown greyed (client senders only). */
	note?: string;
	/** Flagged as conflicting with another comment (D25). */
	conflict?: boolean;
}

/** An item of the version, for the per-item approve boxes. */
export interface ListedItem {
	id: string;
	name: string;
	/** Already approved (carried over or approved earlier): no box. */
	approved?: boolean;
}

/** Whether a panel is the studio's. */
export function isStudioPanel(p: RoundPanel): p is RoundPanelStudio {
	return 'may_record' in p;
}
