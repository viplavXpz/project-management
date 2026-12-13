<script lang="ts">
	/**
	 * The Owner cell's editor (only for someone who may move leads). Choosing a rep first says what
	 * moves ("Moves 4 people at Brightleaf to Rina": the whole company goes with the person, as the
	 * existing move does) and asks; nothing is sent until the person says Move.
	 */
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import ChoiceCell from '$lib/ui/table/edit/ChoiceCell.svelte';
	import type { Option } from '$lib/ui/types';
	import { personDetail } from './api';
	import type { PersonRow } from './columns';
	import { ownerMoveSentence } from './query';

	let { row, options, editor }: {
		row: PersonRow;
		/** The reps. "Unassigned" (the pool) is offered besides. */
		options: Option[];
		editor: { save: (value: unknown, move?: 'down' | 'right' | 'stay') => void; cancel: () => void };
	} = $props();

	let asking = $state(false);

	async function pick(value: string) {
		asking = true;
		const to = value ? (options.find((o) => o.value === value)?.label ?? 'the rep') : null;
		let people = 1;
		try {
			// The person and the colleagues at their company move together.
			const d = await personDetail(row.id);
			people = d.company_id ? d.colleagues.length + 1 : 1;
		} catch {
			// The sentence then says "1 person"; the move itself is not affected.
		}
		const sentence = ownerMoveSentence(people, row.company_name, to);
		const ok = await confirmAction({
			title: sentence,
			body: people > 1 ? 'Everyone at the same company moves together. You can undo it for a moment.' : 'You can undo it for a moment.',
			confirmLabel: 'Move'
		});
		if (ok) editor.save(value, 'stay');
		else editor.cancel();
	}
</script>

{#if !asking}
	<ChoiceCell value={row.owner_id ?? ''} {options} emptyLabel="Unassigned" label="Owner, edit" onsave={(v) => void pick(v)} oncancel={editor.cancel} />
{:else}
	<span class="sr-only" role="status">Checking who moves…</span>
{/if}
