<!--
	An extra round waiting for a Lead Artist (D6): **Accept extra round** counts it and frees its comments
	for work; **Decline** needs a reason, which the client reads ("Extra round not accepted: …").
	Mounted on the review page (studio), and by Slices D and E on the project and the board.
-->
<script lang="ts">
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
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
	let noteError = $state<string | null>(null);
	let message = $state('');
	const uri = $derived(`/api/projects/${projectId}/requests/${requestId}/decide`);

	/** Decline: pressable at once; with no reason it says so under the field (ui-components.md:
	 *  "press and say what is missing", UI audit 23 Dec, no. 76). */
	function decline() {
		if (mutator.busy) return;
		if (note.trim() === '') {
			noteError = 'Write the reason: the client reads it.';
			return;
		}
		noteError = null;
		void decide('decline');
	}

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
	<p>The client asked for an extra round. You can read it; work starts once it is accepted.</p>
	{#if canDecide}
		<div class="actions">
			<button type="button" class="btn quiet" aria-disabled={mutator.busy} onclick={() => !mutator.busy && decide('approve')}>
				Accept extra round
			</button>
			<button type="button" class="btn quiet small" onclick={() => (declining = true)}>Decline</button>
		</div>
	{/if}
	{#if !declining}<FormMessage {message} />{/if}
</article>

<Dialog bind:open={declining} title="Decline the extra round?" size="sm" dismissible={!mutator.busy}>
	<Field label="Reason (the client reads it)" error={noteError}>
		{#snippet children(a)}<textarea class="input" bind:value={note} maxlength="500" rows="3" oninput={() => (noteError = null)} {...a.input}></textarea>{/snippet}
	</Field>
	<FormMessage {message} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (declining = false)}>Cancel</button>
		<button
			type="button"
			class="btn danger"
			aria-disabled={mutator.busy ? 'true' : undefined}
			onclick={decline}>Decline</button
		>
	</div>
</Dialog>

<style>
	.request-card {
		padding: var(--space-3) var(--space-4) var(--space-4);
		border-bottom: 1px solid var(--border);
	}
	.request-card h3 {
		margin: 0;
		font: var(--t-strong);
	}
	.request-card p {
		margin: var(--space-1) 0 var(--space-3);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: 0.5rem;
	}
</style>
