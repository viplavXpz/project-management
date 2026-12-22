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
	import { keptText, nobodyElseText, sameMarket } from './team';
	import type { RepView } from './types';
	import type { components } from '$lib/api/schema';

	let { open = $bindable(false), leaving, owned = null, reps, onsaved }: {
		open?: boolean;
		leaving: { user_id: string; name: string; market?: RepView['market'] };
		/** Everyone they own and those people's companies, from the board; null when not known. */
		owned?: { people: number; companies: number } | null;
		reps: RepView[];
		onsaved: () => void | Promise<void>;
	} = $props();

	let to = $state<string[]>([]);
	let message = $state('');
	let attempt = $state(0);
	const mutator = createMutator();
	const others = $derived(sameMarket(reps, leaving));
	const lines = $derived(handOverLines(leaving.name, owned, others.filter((r) => to.includes(r.user_id)).map((r) => r.name)));

	$effect(() => {
		if (open) {
			to = [];
			message = '';
		}
	});

	async function confirm() {
		if (to.length === 0) return;
		const result = await mutator.run<components['schemas']['BookHandOverResponse']>(
			() => postJson(fetch, `/api/sales/reps/${leaving.user_id}/hand-over`, { to }),
			{
				done: (d) => {
					const n = (d?.moved ?? []).reduce((s, m) => s + m.people, 0);
					const moved = `${leaving.name}'s ${n === 1 ? '1 lead' : `${n} leads`} moved`;
					const kept = keptText(d?.kept ?? []);
					return kept ? `${moved}. ${kept}` : moved;
				},
				invalidate: false,
				messages: { other_market: 'Hand the leads to SDRs of the same market.' },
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
	description="All their leads move now, closed ones too. With several reps the leads are split evenly.">
	<FormMessage {message} {attempt} />
	{#if lines.owns}<p class="said" data-testid="hand-over-owns">{lines.owns}</p>{/if}
	{#if others.length === 0}<p class="said" data-testid="hand-over-nobody">{nobodyElseText(leaving.market)}</p>{/if}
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
	<p class="said quiet">This can't be undone. To move a lead back later, change its Rep on Leads.</p>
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
