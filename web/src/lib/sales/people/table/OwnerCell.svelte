<script lang="ts">
	/**
	 * The Owner cell's editor (only for someone who may move leads). Choosing an SDR first says what
	 * moves ("Moves 1 person to Rina Rep · International": only this person; a company has no
	 * owner) and asks, once: an SDR of the other market adds the server's question to the same
	 * confirm ("This lead is India. Give it to Rina Rep (International)?"), as bulk does, and its
	 * button says "Give it". Nothing is sent until the person says yes; Cancel is quiet.
	 *
	 * Each SDR is labelled with their market, the lead's market's SDRs first (`reps`, from
	 * `/api/sales/reps`; without them the plain names).
	 */
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import ChoiceCell from '$lib/ui/table/edit/ChoiceCell.svelte';
	import type { Option } from '$lib/ui/types';
	import { needsMarketConfirm, otherMarketQuestion, ownerOptions, type MarketRep } from '../../market';
	import { marketAnswered, marketQuestionFor } from './api';
	import type { PersonRow } from './columns';
	import { ownerMoveSentence } from './query';

	let { row, options, reps = [], editor }: {
		row: PersonRow;
		/** The reps. "Unassigned" (the pool) is offered besides. */
		options: Option[];
		/** The SDRs with their markets. */
		reps?: MarketRep[];
		editor: { save: (value: unknown, move?: 'down' | 'right' | 'stay') => void; cancel: () => void };
	} = $props();

	const shown = $derived(ownerOptions(options, reps, row.market ?? null));
	let asking = $state(false);

	async function pick(value: string) {
		asking = true;
		const to = value ? (shown.find((o) => o.value === value)?.label ?? 'the rep') : null;
		// Asked only for an SDR of the other market: the server's words from a dry run, else ours.
		const rep = reps.find((r) => r.user_id === value);
		const market = row.market ?? null;
		const needs = !!value && (rep ? needsMarketConfirm(rep, market) : true);
		const question = needs ? ((await marketQuestionFor(row.id, value)) ?? (rep && market ? otherMarketQuestion(rep, market) : null)) : null;
		const ok = await confirmAction({
			title: ownerMoveSentence(1, to),
			body: 'You can undo it for a moment.',
			...(question ? { note: { text: question, testid: 'other-market-question' } } : {}),
			confirmLabel: question ? 'Give it' : 'Move'
		});
		if (!ok) return editor.cancel();
		if (question) marketAnswered(row.id, value);
		editor.save(value, 'stay');
	}
</script>

{#if !asking}
	<ChoiceCell value={row.owner_id ?? ''} options={shown} emptyLabel="Unassigned" label="Rep, edit" onsave={(v) => void pick(v)} oncancel={editor.cancel} />
{:else}
	<span class="sr-only" role="status">Asking first…</span>
{/if}
