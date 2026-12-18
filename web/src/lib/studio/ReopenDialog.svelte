<!-- Reopening a finished review: the reason goes to the client's history, so it is asked for. -->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import type { StudioMilestone } from '$lib/project/types';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';

	let { projectId, milestone, onclose }: { projectId: string; milestone: StudioMilestone | null; onclose: () => void } = $props();

	const mutator = useMutator();
	let reason = $state('');
	let message = $state('');
	$effect(() => {
		if (milestone) {
			reason = '';
			message = '';
		}
	});
	async function reopen() {
		if (!milestone || mutator.busy) return;
		if (!reason.trim()) {
			message = 'Write the reason the client reads.';
			return;
		}
		const url = `/api/projects/${projectId}/milestones/${milestone.id}/review/reopen`;
		const result = await mutator.run(() => sendJson(fetch, 'POST', url, { reason: reason.trim() }), {
			done: 'Review reopened. Share the next version when it is ready.'
		});
		if (result.status === 'ok') onclose();
		else message = messageOf(result);
	}
</script>

<Dialog
	open={milestone !== null}
	title="Reopen the review of {milestone?.name ?? ''}?"
	size="sm"
	dismissible={!mutator.busy && !reason.trim()}
	onOpenChange={(o) => {
		if (!o) onclose();
	}}
>
	<p>The milestone goes back to In progress and its approvals stay. Share the next version for the client to review it.</p>
	<Field label="Reason" hint="The client reads it in the project history" width="full">
		{#snippet children(a)}<textarea class="input" rows="3" maxlength="500" bind:value={reason} {...a.input}></textarea>{/snippet}
	</Field>
	<FormMessage {message} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={onclose}>Cancel</button>
		<button type="button" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} onclick={reopen}>Reopen review</button>
	</div>
</Dialog>
