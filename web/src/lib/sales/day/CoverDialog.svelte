<script lang="ts">
	/**
	 * Cover for leave (design §9.3): for the chosen dates another rep works this rep's due
	 * follow-ups, call-backs and retries. Nobody's people change owner; after the last day they
	 * are simply back. The dates also become this rep's away dates, so no fresh leads go to them.
	 */
	import { postJson } from '$lib/api/client';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import Select from '$lib/ui/Select.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { nobodyElseText, sameMarket } from './team';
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
	const others = $derived(sameMarket(reps, covered));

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
					other_market: 'Cover must come from the same market.',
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

<Dialog bind:open title="Cover for {covered.name}" description="Their leads stay theirs. The leads due come back to them after the last day.">
	<form class="ui-form" onsubmit={save} novalidate>
		<FormMessage {message} {attempt} />
		{#if others.length === 0}<p data-testid="cover-nobody">{nobodyElseText(covered.market)}</p>{/if}
		<Field label="Who covers">
			{#snippet children(a)}<Select bind:value={covering} placeholder="Choose a rep" options={others.map((r) => ({ value: r.user_id, label: r.name }))} testid="cover-by" {...a.kit} />{/snippet}
		</Field>
		<Field label="First day" width="date">
			{#snippet children(a)}<DatePicker bind:value={from} label="First day" testid="cover-from" {...a.kit} />{/snippet}
		</Field>
		<Field label="Last day" width="date">
			{#snippet children(a)}<DatePicker bind:value={to} label="Last day" min={from || undefined} testid="cover-to" {...a.kit} />{/snippet}
		</Field>
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
			<button type="submit" class="btn primary" data-testid="cover-save">Start cover</button>
		</div>
	</form>
</Dialog>
