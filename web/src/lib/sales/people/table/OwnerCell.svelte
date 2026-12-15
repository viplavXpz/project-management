<script lang="ts">
	/**
	 * The Owner cell's editor (only for someone who may move leads). Choosing a rep first says what
	 * moves ("Moves 1 person to Rina": only this person; a company has no owner) and asks; nothing is
	 * sent until the person says Move.
	 */
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import ChoiceCell from '$lib/ui/table/edit/ChoiceCell.svelte';
	import type { Option } from '$lib/ui/types';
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
		const sentence = ownerMoveSentence(1, to);
		const ok = await confirmAction({
			title: sentence,
			body: 'You can undo it for a moment.',
			confirmLabel: 'Move'
		});
		if (ok) editor.save(value, 'stay');
		else editor.cancel();
	}
</script>

{#if !asking}
	<ChoiceCell value={row.owner_id ?? ''} {options} emptyLabel="Unassigned" label="Owner, edit" onsave={(v) => void pick(v)} oncancel={editor.cancel} />
{:else}
	<span class="sr-only" role="status">Asking first…</span>
{/if}
