<!--
	The client asks for a round past the limit: accept it (its comments can be worked on, the round
	counts) or decline it with a reason the client reads.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { versionName, type Thing } from './things';

	let { thing, onclose }: { thing: Thing | null; onclose: () => void } = $props();

	const mutator = createMutator();
	let declining = $state(false);
	let note = $state('');
	let message = $state('');
	let noteError = $state('');
	$effect(() => {
		if (thing)
			untrack(() => {
				declining = false;
				note = '';
				message = '';
				noteError = '';
			});
	});

	async function decide(decision: 'approve' | 'decline') {
		if (!thing || mutator.busy) return;
		message = '';
		if (decision === 'decline' && !note.trim()) {
			noteError = 'Write the reason the client reads.';
			return;
		}
		const result = await mutator.run(
			() =>
				sendJson(
					fetch,
					'POST',
					`/api/projects/${thing.project_id}/requests/${thing.request_id}/decide`,
					decision === 'approve' ? { decision } : { decision, note: note.trim() }
				),
			{ done: decision === 'approve' ? 'Extra round accepted. Work can start.' : 'Extra round declined.' }
		);
		if (result.status === 'ok') onclose();
		else message = messageOf(result);
	}
</script>

<Dialog
	open={thing !== null}
	title="Extra round {thing?.round_number ?? ''} for {thing?.milestone_name ?? ''}?"
	class="extra-round"
	dismissible={!mutator.busy && !note.trim()}
	onOpenChange={(o) => {
		if (!o) onclose();
	}}
>
	{#if thing}
		<p>
			{thing.client_company_name} sent {thing.comment_count === 1 ? '1 comment' : `${thing.comment_count} comments`} on {versionName(thing)}
			after the included rounds. <a href="/projects/{thing.project_id}/versions/{thing.version_id}">Read them</a>
		</p>
		{#if declining}
			<Field label="Reason" hint="The client reads it" error={noteError} width="full">
				{#snippet children(a)}<textarea class="input" rows="3" maxlength="500" bind:value={note} {...a.input}></textarea>{/snippet}
			</Field>
		{/if}
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={onclose}>Go back</button>
			{#if declining}
				<button type="button" class="btn danger" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => decide('decline')}>Decline</button>
			{:else}
				<button type="button" class="btn quiet" onclick={() => (declining = true)}>Decline…</button>
				<button type="button" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => decide('approve')}>Accept extra round</button>
			{/if}
		</div>
	{/if}
</Dialog>
