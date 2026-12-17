<!--
	Approve the whole version (client, `version.approve`, D17). What will not be made comes first, in its
	own words (M5), then what was not checked and what the approval means. With unsent comments (D7, owner
	16 Dec) it approves with them as notes, using no feedback round, or goes to "Send for changes"
	instead. A lost connection is said here and nothing is approved.
-->
<script lang="ts">
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { NETWORK_ERROR, messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { api, sendJson } from '$lib/api/client';
	import type { ListedComment, RoundPanelClient } from './dialogs';
	import { APPROVE_WITH_NOTES, count, sendForChanges } from './room-rules';

	let {
		open = $bindable(false),
		projectId,
		versionId,
		versionLabel,
		milestoneName,
		label,
		panel,
		missing,
		unopened = [],
		comments = [],
		onsend,
		onapproved
	}: {
		open?: boolean;
		projectId: string;
		versionId: string;
		/** "Version 3". */
		versionLabel: string;
		milestoneName: string;
		/** The bar's own words, so the dialog's button says the same. */
		label: string;
		panel: RoundPanelClient;
		/** The comments the studio has not made, in full. */
		missing: { id: string; body: string; item: string }[];
		unopened?: string[];
		/** The comments the page knows, to show the notes in their own words. */
		comments?: ListedComment[];
		/** "Send for changes" instead: the send dialog. */
		onsend?: () => void;
		onapproved?: () => void;
	} = $props();

	const mutator = useMutator();
	let message = $state('');
	const drafts = $derived(panel.drafts.length);
	/** D7: the drafts can go as notes with the approval, unless an extra round waits for the studio. */
	const withNotes = $derived(drafts > 0 && panel.powers.send && !panel.extra_pending);
	const byId = $derived(new Map(comments.map((c) => [c.id, c])));
	const unchecked = $derived(Math.max(0, panel.addressed_total - panel.verdicts.length));
	$effect.pre(() => {
		if (open) message = '';
	});

	async function approve() {
		if (mutator.busy) return;
		message = '';
		const url = `/api/projects/${projectId}/versions/${versionId}/approve`;
		const notes = withNotes ? [...panel.drafts] : [];
		const result = await mutator.run(() => (notes.length ? sendJson(fetch, 'POST', url, { notes }) : api(fetch, url, { method: 'POST' })), {
			invalidate: false
		});
		if (result.status === 'ok') {
			open = false;
			onapproved?.();
		} else if (result.status === 'error') {
			message = result.message === NETWORK_ERROR ? 'Not approved. Check your connection and try again.' : messageOf(result);
		}
	}
</script>

<Dialog bind:open title="Approve {versionLabel} of {milestoneName}?" size="md" dismissible={!mutator.busy}>
	{#if drafts > 0 && !withNotes}
		<p>{count(drafts, 'comment')} from your team {drafts === 1 ? 'is' : 'are'} not sent yet. Send or delete {drafts === 1 ? 'it' : 'them'} first.</p>
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Go back</button>
		</div>
	{:else}
		{#if withNotes}
			<div data-testid="approve-notes">
				<p>
					{drafts === 1 ? 'This comment goes' : `These ${drafts} comments go`} to the studio as notes with your approval. No feedback round is used,
					and the studio moves on: for a bigger change, send for changes instead.
				</p>
				<ul>{#each panel.drafts as id (id)}<li>{byId.get(id)?.body ?? 'Comment'} {#if byId.get(id)?.item}<span>({byId.get(id)?.item})</span>{/if}</li>{/each}</ul>
			</div>
		{/if}
		{#if missing.length > 0}
			<div class="warning" data-testid="approve-missing">
				<p>{missing.length === 1 ? 'This will not be made:' : `These ${missing.length} will not be made:`}</p>
				<ul>{#each missing as m (m.id)}<li>{m.body} <span>({m.item})</span></li>{/each}</ul>
			</div>
		{/if}
		{#if unchecked > 0}
			<p data-testid="approve-note">
				{unchecked === 1 ? '1 change you have not answered counts' : `${unchecked} changes you have not answered count`} as fine.
			</p>
		{/if}
		{#if unopened.length > 0}<p data-testid="unopened">You have not opened: {unopened.join(', ')}.</p>{/if}
		<p>The studio moves on to the next step. If this is the final review, it is your sign-off for delivery.</p>
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Go back</button>
			{#if withNotes && onsend}
				<button
					type="button"
					class="btn quiet"
					onclick={() => {
						open = false;
						onsend?.();
					}}>{sendForChanges(panel)}</button
				>
			{/if}
			<button type="button" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} onclick={approve} data-testid="approve-confirm">
				{mutator.busy ? 'Approving' : withNotes ? APPROVE_WITH_NOTES : label}
			</button>
		</div>
	{/if}
</Dialog>

<style>
	p {
		margin: 0 0 var(--space-3);
	}
	.warning {
		margin-bottom: var(--space-3);
		padding-left: var(--space-3);
		border-left: 2px solid var(--warning);
		color: var(--text-strong);
	}
	.warning p {
		margin: 0;
		color: var(--warning);
	}
	[data-testid='approve-notes'] ul {
		margin: 0 0 var(--space-3);
	}
	ul {
		margin: 0;
		padding-left: var(--space-5);
		max-height: 40dvh;
		overflow-y: auto;
		white-space: pre-wrap;
	}
	li span {
		color: var(--text-2);
	}
</style>
