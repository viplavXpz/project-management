<!--
	Approve the whole version (client, `version.approve`, D17): "Approve Version 3 of Hero film?
	This completes the review." With unsent drafts it says so instead (the server refuses with
	`pending_comments` too).
-->
<script lang="ts">
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import type { RoundPanelClient } from './dialogs';
	import { approveNotes } from './review-rules';

	let {
		open = $bindable(false),
		projectId,
		versionId,
		versionLabel,
		milestoneName,
		itemCount,
		panel,
		onapproved
	}: {
		open?: boolean;
		projectId: string;
		versionId: string;
		/** "Version 3". */
		versionLabel: string;
		milestoneName: string;
		itemCount: number;
		panel: RoundPanelClient;
		onapproved?: () => void;
	} = $props();

	const mutator = useMutator();
	let message = $state('');
	const drafts = $derived(panel.drafts.length);
	const checks = $derived(panel.addressed_total);
	/** P-11: what approving also does (confirms unchecked changes; the final review is the delivery sign-off). */
	const notes = $derived(approveNotes(panel.addressed_total, panel.verdicts.length, panel.unaddressed_sent ?? 0));

	async function approve() {
		message = '';
		const result = await mutator.run(
			() =>
				fetch(`/api/projects/${projectId}/versions/${versionId}/approve`, {
					method: 'POST',
					credentials: 'include'
				}),
			{ invalidate: false, done: 'Approved. The review of this milestone is complete.' }
		);
		if (result.status === 'ok') {
			open = false;
			onapproved?.();
		} else if (result.status === 'error') {
			message = messageOf(result);
		}
	}
</script>

<Dialog bind:open title="Approve {versionLabel} of {milestoneName}?" size="sm" dismissible={!mutator.busy}>
	{#if drafts > 0}
		<p>Send or delete your draft comments first. Your team has {drafts} {drafts === 1 ? 'draft' : 'drafts'} waiting.</p>
		<div class="ui-dialog__actions">
			<button type="button" class="btn secondary" onclick={() => (open = false)}>Close</button>
		</div>
	{:else}
		<p>
			This completes the review. {itemCount} {itemCount === 1 ? 'item' : 'items'}{#if checks > 0}, {checks}
				checked {checks === 1 ? 'change' : 'changes'}{/if}.
		</p>
		{#each notes as note (note)}<p data-testid="approve-note">{note}</p>{/each}
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn secondary" onclick={() => (open = false)}>Cancel</button>
			<button
				type="button"
				class="btn primary"
				aria-disabled={mutator.busy}
				onclick={() => !mutator.busy && approve()}
				data-testid="approve-confirm">Approve</button
			>
		</div>
	{/if}
</Dialog>
