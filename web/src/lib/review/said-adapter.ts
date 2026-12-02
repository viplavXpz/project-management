/**
 * "Client said…" from the review room. The sheet itself is W3's `$lib/said/ClientSaid.svelte`; until it
 * exists the room calls the record dialogs of Plan 3B and 4 through this one function.
 *
 * **To switch over (W3):** in `SaidHost.svelte` render `<ClientSaid …/>` instead of the chooser and the
 * old `RecordFeedbackDialog`, fed from the same `SaidContext`; then delete `recordApproval` below. The
 * room itself only does three things and needs no change: it renders `<SaidHost bind:this={said} {context} />`
 * and calls `said.open()` ("Client said…") or `said.open('changes')` ("Record 2 comments").
 *
 * What must stay true whoever draws it: how the client told us is never preselected, a recorded approval
 * names the client's unsent comments it leaves behind (`approval-check`, M1), nothing is recorded
 * without a note, and `onrecorded` runs after a success so the room reads its panel again.
 */
import { api, sendJson } from '$lib/api/client';
import type { components } from '$lib/api/schema';
import type { Mutator } from '$lib/ui/mutate.svelte';
import { outcomeOf, recordDecision } from '$lib/ui/record.svelte';
import type { ListedComment, ListedItem, RoundPanelStudio } from './dialogs';
import { firstName } from '$lib/project/contact';
import { count } from './room-rules';

/** What the sheet is about: one version that is with the client. */
export interface SaidContext {
	projectId: string;
	versionId: string;
	/** "Version 2" (the client's number). */
	versionLabel: string;
	milestoneName: string;
	panel: RoundPanelStudio;
	comments: ListedComment[];
	items: ListedItem[];
	/** The earliest day an agreement may carry. */
	min?: string;
	/** Write the client's words down on the picture (the comment box opens as "The client said this"). */
	onwrite: () => void;
	onrecorded: () => void;
}

type ApprovalCheck = components['schemas']['ApprovalCheck'];

/** "2 unsent comments by Dev will not be sent": names and counts, never the words. */
export function notSentLines(check: ApprovalCheck | null): string[] {
	return (check?.not_sent ?? []).map(
		(n) => `${count(n.count, 'unsent comment')} by ${firstName(n.name)} will not be sent.`
	);
}

/** Record that the client approved this version. Resolves when the dialog has closed. */
export async function recordApproval(m: Mutator, c: SaidContext, trigger: HTMLElement | null): Promise<void> {
	const base = `/api/projects/${c.projectId}/versions/${c.versionId}`;
	let check: ApprovalCheck | null = null;
	try {
		const res = await api(fetch, `${base}/approval-check`);
		if (res.ok) check = (await res.json()) as ApprovalCheck;
	} catch {
		// The record call answers the same: the sheet still opens.
	}
	const lines = notSentLines(check);
	if (c.panel.client_started && lines.length === 0) {
		lines.push('The client has started this review in the portal; anything they have not sent will not be sent.');
	}
	if (c.panel.logged.length > 0) {
		lines.push(
			`${count(c.panel.logged.length, 'comment')} you wrote down for the client ${c.panel.logged.length === 1 ? 'is' : 'are'} not recorded yet and will stay out.`
		);
	}
	await recordDecision({
		title: "Record the client's approval",
		summary: `Approve ${c.versionLabel} of ${c.milestoneName} for the client?`,
		items: lines.length ? lines : undefined,
		confirmLabel: 'Record approval',
		min: c.min,
		submit: async (agreed) => {
			const result = await m.run(() => sendJson(fetch, 'POST', `${base}/record-approval`, { agreed }), {
				trigger,
				invalidate: false
			});
			if (result.status === 'ok') c.onrecorded();
			return outcomeOf(result);
		}
	});
}
