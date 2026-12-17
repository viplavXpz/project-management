<script lang="ts">
	/**
	 * Move their leads to… (design §9.3): a leaver's (or an absent rep's) whole book to one rep or
	 * split evenly across several, person by person; it happens now. The dialog says how many
	 * people move and who gets how many, and that it can't be undone (UX review 6.4).
	 */
	import { handOverLines } from '../lead/board';
	import { postJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import type { RepView } from './types';

	let { open = $bindable(false), leaving, owned = null, reps, onsaved }: {
		open?: boolean;
		leaving: { user_id: string; name: string };
		/** Everyone they own and those people's companies, from the board; null when not known. */
		owned?: { people: number; companies: number } | null;
		reps: RepView[];
		onsaved: () => void | Promise<void>;
	} = $props();

	let to = $state<string[]>([]);
	let message = $state('');
	let attempt = $state(0);
	const mutator = createMutator();
	const others = $derived(reps.filter((r) => r.user_id !== leaving.user_id));
	const lines = $derived(handOverLines(leaving.name, owned, others.filter((r) => to.includes(r.user_id)).map((r) => r.name)));

	$effect(() => {
		if (open) {
			to = [];
			message = '';
		}
	});

	async function confirm() {
		if (to.length === 0) return;
		const result = await mutator.run<{ moved: { rep_id: string; people: number }[] }>(
			() => postJson(fetch, `/api/sales/reps/${leaving.user_id}/hand-over`, { to }),
			{
				done: (d) => {
					const n = (d?.moved ?? []).reduce((s, m) => s + m.people, 0);
					return `${leaving.name}'s ${n === 1 ? '1 person' : `${n} people`} moved`;
				},
				invalidate: false,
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

<Dialog bind:open title="Move {leaving.name}'s leads"
	description="Everyone they own moves now, closed leads too. With several reps the people are split evenly.">
	<FormMessage {message} {attempt} />
	{#if lines.owns}<p class="said" data-testid="hand-over-owns">{lines.owns}</p>{/if}
	<fieldset class="checks to">
		<legend>To</legend>
		{#each others as r (r.user_id)}
			<label class="check">
				<input
					type="checkbox"
					checked={to.includes(r.user_id)}
					onchange={(e) => (to = e.currentTarget.checked ? [...to, r.user_id] : to.filter((x) => x !== r.user_id))}
				/>
				{r.name}
			</label>
		{/each}
	</fieldset>
	{#if lines.split}<p class="said" aria-live="polite" data-testid="hand-over-split">{lines.split}</p>{/if}
	<p class="said quiet">This can't be undone. To move someone back later, change their owner on People.</p>
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
		<button type="button" class="btn danger" aria-disabled={to.length === 0 ? 'true' : undefined} onclick={confirm} data-testid="hand-over-confirm">Move their leads</button>
	</div>
</Dialog>

<style>
	.said {
		margin: var(--space-3) 0 0;
	}
	.said.quiet {
		color: var(--text-2);
	}
	.to {
		margin: var(--space-4) 0;
	}
	.to legend {
		font: var(--t-label);
		color: var(--text-2);
		margin-bottom: var(--space-2);
	}
</style>
