<script lang="ts">
	/**
	 * Cover for leave (design §9.3): for the chosen dates another rep works this rep's due
	 * follow-ups, call-backs and retries. Nobody's people change owner; after the last day they
	 * are simply back. The dates also become this rep's away dates, so no fresh leads go to them.
	 */
	import { postJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import type { RepView } from './types';

	let { open = $bindable(false), covered, reps, onsaved }: {
		open?: boolean;
		covered: RepView;
		reps: RepView[];
		onsaved: () => void | Promise<void>;
	} = $props();

	let covering = $state('');
	let from = $state('');
	let to = $state('');
	let message = $state('');
	let attempt = $state(0);
	const mutator = createMutator();
	const others = $derived(reps.filter((r) => r.user_id !== covered.user_id));

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (!covering || !from || !to) {
			message = 'Choose who covers, and the first and last day.';
			attempt++;
			return;
		}
		const name = others.find((r) => r.user_id === covering)?.name ?? 'They';
		const result = await mutator.run(
			() =>
				postJson(fetch, '/api/sales/cover', {
					covered_rep: covered.user_id,
					covering_rep: covering,
					from_on: from,
					to_on: to
				}),
			{
				done: `${name} covers ${covered.name}`,
				invalidate: false,
				messages: {
					same_rep: 'A rep cannot cover for themself.',
					dates_invalid: 'The last day must be on or after the first, within a year.'
				},
				onOk: async () => {
					open = false;
					await onsaved();
				}
			}
		);
		message = messageOf(result);
		if (result.status === 'error') attempt++;
	}
</script>

<Dialog bind:open title="Cover for {covered.name}" description="Ownership does not change. Their due people come back to them after the last day.">
	<form class="ui-form" onsubmit={save} novalidate>
		<FormMessage {message} {attempt} />
		<label class="fld">
			<span>Who covers</span>
			<select class="input" bind:value={covering} data-testid="cover-by">
				<option value="" disabled>Choose a rep</option>
				{#each others as r (r.user_id)}<option value={r.user_id}>{r.name}</option>{/each}
			</select>
		</label>
		<label class="fld"><span>First day</span><input class="input" type="date" bind:value={from} data-testid="cover-from" /></label>
		<label class="fld"><span>Last day</span><input class="input" type="date" bind:value={to} data-testid="cover-to" /></label>
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
			<button type="submit" class="btn primary" data-testid="cover-save">Start cover</button>
		</div>
	</form>
</Dialog>

<style>
	.fld {
		display: grid;
		gap: var(--space-1);
		margin-bottom: var(--space-3);
	}
</style>
