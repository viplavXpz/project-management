<!--
	An extra round waiting for a Lead (D6): **Accept extra round** counts it and frees its comments
	for work; **Decline** needs a reason, which the client reads ("Extra round not accepted: …").
	Mounted on the review page (studio), and by Slices D and E on the project and the board.
-->
<script lang="ts">
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { sendJson } from '$lib/api/client';

	let {
		projectId,
		requestId,
		label,
		canDecide,
		ondecided
	}: {
		projectId: string;
		requestId: string;
		/** "Extra round 4 · Layout review". */
		label: string;
		/** The caller holds `extra_round.decide`. */
		canDecide: boolean;
		ondecided?: () => void;
	} = $props();

	const mutator = useMutator();
	let declining = $state(false);
	let note = $state('');
	let message = $state('');
	const uri = $derived(`/api/projects/${projectId}/requests/${requestId}/decide`);

	async function decide(decision: 'approve' | 'decline') {
		message = '';
		const result = await mutator.run(
			() => sendJson(fetch, 'POST', uri, decision === 'approve' ? { decision } : { decision, note: note.trim() }),
			{
				invalidate: false,
				done: decision === 'approve' ? 'Extra round accepted. Work can start.' : 'Extra round declined.'
			}
		);
		if (result.status === 'ok') {
			declining = false;
			note = '';
			ondecided?.();
		} else if (result.status === 'error') {
			message = messageOf(result);
		}
	}
</script>

<article class="request-card" data-testid="request-card">
	<h3 data-focus-title>{label}</h3>
	<p>Extra round requested. The studio can read it; work starts once a Lead accepts it.</p>
	{#if canDecide}
		<div class="actions">
			<button type="button" class="btn primary" aria-disabled={mutator.busy} onclick={() => !mutator.busy && decide('approve')}>
				Accept extra round
			</button>
			<button type="button" class="btn secondary" onclick={() => (declining = true)}>Decline</button>
		</div>
	{/if}
	{#if !declining}<FormMessage {message} />{/if}
</article>

<Dialog bind:open={declining} title="Decline the extra round?" size="sm" dismissible={!mutator.busy}>
	<label class="form-row">
		<span>Reason (the client reads it)</span>
		<textarea bind:value={note} maxlength="500" rows="3" required></textarea>
	</label>
	<FormMessage {message} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn secondary" onclick={() => (declining = false)}>Cancel</button>
		<button
			type="button"
			class="btn danger"
			aria-disabled={mutator.busy || note.trim() === ''}
			onclick={() => !mutator.busy && note.trim() !== '' && decide('decline')}>Decline</button
		>
	</div>
</Dialog>

<style>
	.request-card {
		border: 1px dashed var(--border);
		border-radius: 0.5rem;
		padding: 0.75rem 1rem;
	}
	.request-card h3 {
		margin: 0;
		font-size: 1rem;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: 0.5rem;
	}
	.form-row {
		display: grid;
		gap: 0.25rem;
	}
</style>
