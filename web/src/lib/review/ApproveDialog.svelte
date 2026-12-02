<!--
	Approve the whole version (client, `version.approve`, D17). What will not be made comes first, in its
	own words (M5), then what was not checked and what the approval means. Any other state (a colleague's
	unsent comment, a lost connection) is said here and nothing is approved.
-->
<script lang="ts">
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { NETWORK_ERROR, messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { api } from '$lib/api/client';
	import type { RoundPanelClient } from './dialogs';
	import { count } from './room-rules';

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
		onapproved?: () => void;
	} = $props();

	const mutator = useMutator();
	let message = $state('');
	const drafts = $derived(panel.drafts.length);
	const unchecked = $derived(Math.max(0, panel.addressed_total - panel.verdicts.length));
	$effect.pre(() => {
		if (open) message = '';
	});

	async function approve() {
		if (mutator.busy) return;
		message = '';
		const result = await mutator.run(() => api(fetch, `/api/projects/${projectId}/versions/${versionId}/approve`, { method: 'POST' }), {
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
	{#if drafts > 0}
		<p>{count(drafts, 'comment')} from your team {drafts === 1 ? 'is' : 'are'} not sent yet. Send or delete {drafts === 1 ? 'it' : 'them'} first.</p>
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Go back</button>
		</div>
	{:else}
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
			<button type="button" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} onclick={approve} data-testid="approve-confirm">
				{mutator.busy ? 'Approving' : label}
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
