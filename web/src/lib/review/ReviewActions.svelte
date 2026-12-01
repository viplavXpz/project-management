<!--
	The review page's action bar (Plan 4 Slice B), mounted in the page's `slice B: actions`
	region. It reads `GET …/versions/{vid}/round` and shows, per audience:

	- client: the round badge; **Send feedback to studio** (when `powers.send`) or "Your client
	  lead sends the feedback"; **Approve** (when `powers.approve`) or "Your client lead approves,
	  or tells the studio, who records it for you"; banners for a pending extra round and for an
	  approval (the client's own, or recorded by the studio on their behalf);
	- studio with `may_record`: **Record as round N** and **Record the client's approval**; the
	  pending extra round's `RequestCard`; the D40 notes when nobody at the client can act.

	On a phone it is fixed to the bottom of the screen. Every write uses `invalidate: false` and
	then calls `onchanged`, so the player never reloads while someone writes.
-->
<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { istToday } from '$lib/format';
	import { versionDueLine } from '$lib/project/review-summary';
	import { api, sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { outcomeOf, recordDecision } from '$lib/ui/record.svelte';
	import ApproveDialog from './ApproveDialog.svelte';
	import RecordFeedbackDialog from './RecordFeedbackDialog.svelte';
	import RequestCard from './RequestCard.svelte';
	import RoundBadge from './RoundBadge.svelte';
	import SendDialog from './SendDialog.svelte';
	import {
		isStudioPanel,
		type ListedComment,
		type ListedItem,
		type RoundPanel,
		type RoundPanelClient,
		type RoundPanelStudio
	} from './dialogs';
	import { addressedLine, agreedLine, dayMonth, recordLabel } from './round-lines';
	import { noteDetail } from './review-rules';

	let {
		projectId,
		versionId,
		versionLabel,
		milestoneName,
		comments,
		items,
		canDecideExtra = false,
		recordMin,
		onchanged,
		onrequests
	}: {
		projectId: string;
		versionId: string;
		/** "Version 3" (the client's number). */
		versionLabel: string;
		milestoneName: string;
		/** The comments the page's store knows (to name the batch's ids in the dialogs). */
		comments: ListedComment[];
		items: ListedItem[];
		/** The studio caller holds `extra_round.decide`. */
		canDecideExtra?: boolean;
		/** The earliest day a recorded agreement may carry. */
		recordMin?: string;
		/** After any write: the page refreshes its comment store. */
		onchanged?: () => void;
		/** Studio: the project's open extra-round requests (rounds whose comments wait for a Lead). */
		onrequests?: (requests: { id: string; label: string; round_id?: string | null }[]) => void;
	} = $props();

	const mutator = useMutator();
	let panel = $state<RoundPanel | null>(null);
	let sendOpen = $state(false);
	let approveOpen = $state(false);
	let recordOpen = $state(false);
	let message = $state('');
	let recordedNotice = $state('');
	/** The label `/requests` gives the pending extra round: "Extra round 4 · Layout review". */
	let requestLabels = $state<Record<string, string>>({});
	/** P-10: "Feedback due Tue 8 Dec" while this version waits on the client (both audiences). */
	let dueText = $state('');

	async function loadDue() {
		try {
			const res = await api(fetch, `/api/projects/${projectId}/review`);
			if (!res.ok) return;
			const body = (await res.json()) as { milestones?: Parameters<typeof versionDueLine>[0] };
			dueText = versionDueLine(body.milestones ?? [], versionId, istToday());
		} catch {
			// Extra information: the bar works without it.
		}
	}
	onMount(() => void loadDue());

	export async function refresh() {
		const res = await api(fetch, `/api/projects/${projectId}/versions/${versionId}/round`);
		if (res.ok) panel = (await res.json()) as RoundPanel;
		if (panel && isStudioPanel(panel) && panel.extra_pending) {
			const rq = await api(fetch, `/api/projects/${projectId}/requests`);
			if (rq.ok) {
				const list = (await rq.json()) as { id: string; label: string; round_id?: string | null }[];
				requestLabels = Object.fromEntries(list.map((r) => [r.id, r.label]));
				onrequests?.(list);
			}
		} else {
			onrequests?.([]);
		}
	}

	// The bar's counts and the dialogs' lists come from the round panel, so read it again when
	// the page's comments change (a draft saved, a change checked, a colleague's send) and
	// right before a dialog opens: a draft written a moment ago must be in the send.
	const signature = $derived(comments.map((c) => `${c.id}:${c.label}`).join('|'));
	$effect(() => {
		void signature;
		// A dialog that is open keeps the lists it showed: the send answers `batch_changed` if they moved.
		if (sendOpen || approveOpen || recordOpen) return;
		untrack(() => void refresh());
	});
	async function openDialog(which: 'send' | 'approve') {
		await refresh();
		if (which === 'send') sendOpen = true;
		else approveOpen = true;
	}

	async function changed() {
		void loadDue();
		await refresh();
		onchanged?.();
	}

	const client = $derived(panel && !isStudioPanel(panel) ? (panel as RoundPanelClient) : null);
	const studio = $derived(panel && isStudioPanel(panel) ? (panel as RoundPanelStudio) : null);
	/** The items, with the ones whose file is already approved (carried over) marked: no approve box for them. */
	const listed = $derived<ListedItem[]>(
		items.map((i) => ({ ...i, approved: !!panel?.approved_items?.includes(i.id) }))
	);
	const writable = $derived(!!panel && panel.is_current && !panel.archived && panel.state !== 'approved');

	async function recordApproval(trigger: HTMLElement | null) {
		if (!studio) return;
		message = '';
		const started = studio.client_started;
		await recordDecision({
			title: "Record the client's approval",
			summary: `Approve ${versionLabel} of ${milestoneName} for the client?`,
			// D24/D39: one bit (app.client_review_started): no count, no content.
			items: started ? ['The client has started this review in the portal; anything they have not sent will not be sent.'] : undefined,
			confirmLabel: 'Record approval',
			min: recordMin,
			submit: async (agreed) => {
				const result = await mutator.run(
					() =>
						sendJson(fetch, 'POST', `/api/projects/${projectId}/versions/${versionId}/record-approval`, {
							agreed
						}),
					{ trigger, invalidate: false, done: "The client's approval is recorded." }
				);
				if (result.status === 'ok') await changed();
				else if (result.status === 'error') message = messageOf(result);
				return outcomeOf(result);
			}
		});
	}
</script>

{#if panel}
	<div class="review-actions" data-testid="review-actions" data-bottom-bar>
		<div class="bar">
			{#if writable && !(client && panel.extra_pending)}
				<RoundBadge next={panel.round_next} audience={studio ? 'studio' : 'client'} />
			{/if}
			{#if dueText}
				<p class="hint" data-testid="due-line">{dueText}</p>
			{/if}
			{#if client && client.addressed_total > 0}
				<p class="hint" data-testid="addressed-line">{addressedLine(client.addressed_total, client.addressed_total + client.carried_open)}</p>
			{/if}

			{#if client}
				{#if writable}
					{#if client.powers.send}
						<button type="button" class="btn primary" onclick={() => openDialog('send')} data-testid="send-feedback">
							Send feedback to studio{#if client.drafts.length > 0}&nbsp;({client.drafts.length}){/if}
						</button>
					{:else}
						<p class="hint">Your client lead sends the feedback.</p>
					{/if}
					{#if client.powers.approve}
						<button type="button" class="btn secondary" onclick={() => openDialog('approve')} data-testid="approve">
							Approve
						</button>
					{:else}
						<p class="hint">Your client lead approves, or tells the studio, who records it for you.</p>
					{/if}
				{/if}
			{:else if studio}
				{#if writable && studio.may_record}
					<button type="button" class="btn primary" onclick={() => (recordOpen = true)} data-testid="record-round">
						{recordLabel(studio.round_next, studio.logged.length)}
					</button>
					<button
						type="button"
						class="btn secondary"
						onclick={(e) => recordApproval(e.currentTarget)}
						data-testid="record-approval"
					>
						Record the client's approval
					</button>
				{/if}
			{/if}
		</div>

		{#if panel.extra_pending}
			{#if client}
				<p class="banner" role="status">Waiting for the studio to accept the extra round.</p>
			{:else if studio?.request_id}
				<RequestCard
					{projectId}
					requestId={studio.request_id}
					label={requestLabels[studio.request_id] ?? `Extra round · ${milestoneName}`}
					canDecide={canDecideExtra}
					ondecided={changed}
				/>
			{/if}
		{/if}

		{#if panel.approved}
			<p class="banner" role="status">
				{#if client}
					{#if client.approved?.on_behalf}
						Approved for you by the studio · {agreedLine(client.approved.on_behalf)}.
						{#if noteDetail(client.approved.on_behalf.note)}
							<span class="detail" data-testid="approval-note">{noteDetail(client.approved.on_behalf.note)}</span>
						{/if}
						{#if client.drafts.length > 0}
							The studio recorded your approval on {dayMonth(client.approved.on)}; your unsent comments were not sent.
						{/if}
					{:else}
						You approved this on {dayMonth(client.approved!.on)}.
					{/if}
				{:else if studio?.approved?.on_behalf}
					Approved for the client by {studio.approved.on_behalf.recorded_by.name} · {agreedLine(studio.approved.on_behalf)}.
					{#if noteDetail(studio.approved.on_behalf.note)}
						<span class="detail" data-testid="approval-note">{noteDetail(studio.approved.on_behalf.note)}</span>
					{/if}
				{:else if studio?.approved}
					Approved by the client on {dayMonth(studio.approved.on)}.
				{/if}
			</p>
		{/if}

		{#if studio && (studio.nobody_can_send || studio.nobody_can_approve)}
			<p class="hint">
				{studio.nobody_can_send
					? 'Nobody at the client can send feedback in the portal; log what they tell you.'
					: 'Nobody at the client can approve in the portal; record their approval when they give it.'}
			</p>
		{/if}
		{#if recordedNotice}<p class="hint" role="status">{recordedNotice}</p>{/if}
		<FormMessage {message} />
	</div>

	{#if client}
		<SendDialog
			bind:open={sendOpen}
			{projectId}
			{versionId}
			panel={client}
			{comments}
			items={listed}
			onsent={changed}
		/>
		<ApproveDialog
			bind:open={approveOpen}
			{projectId}
			{versionId}
			{versionLabel}
			{milestoneName}
			itemCount={items.length}
			panel={client}
			onapproved={changed}
		/>
	{:else if studio}
		<RecordFeedbackDialog
			bind:open={recordOpen}
			{projectId}
			{versionId}
			panel={studio}
			{comments}
			items={listed}
			min={recordMin}
			onrecorded={(a) => {
				recordedNotice = a?.extra ? 'Recorded as an extra round: a Lead accepts it before work starts.' : '';
				void changed();
			}}
		/>
	{/if}
{/if}

<style>
	.review-actions {
		display: grid;
		gap: 0.5rem;
	}
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.5rem;
	}
	.bar .btn {
		min-height: 44px;
	}
	.hint {
		margin: 0;
		color: var(--muted);
	}
	.banner {
		margin: 0;
		padding: 0.5rem 0.75rem;
		border: 1px solid var(--border);
		border-radius: 0.5rem;
	}
	.detail {
		display: block;
		color: var(--text-2);
	}
	@media (max-width: 767px) {
		.review-actions {
			position: sticky;
			bottom: 0;
			background: var(--surface, var(--bg));
			padding: 0.5rem 1rem calc(0.5rem + env(safe-area-inset-bottom));
			border-top: 1px solid var(--border);
			z-index: 5;
		}
		/* P-3: with several items the page's fixed item bar (about 64 px tall, z 50) sits at the
		   bottom, so these actions stick just above it instead of under it. */
		:global(.review:has(.bottom-bar)) .review-actions {
			bottom: calc(64px + env(safe-area-inset-bottom));
			padding-bottom: 0.5rem;
		}
	}
</style>
