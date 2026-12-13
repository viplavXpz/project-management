<script lang="ts">
	/**
	 * The Owner cell's editor: a picker of the reps. Choosing one says what moves, in a question
	 * ("Moves Brightleaf and its 4 people to Rina"), and saves only on "Move"; Cancel leaves the
	 * owner as it was. The move itself is the existing one (`POST /api/sales/assign`), so a person's
	 * owner still always matches the company's.
	 */
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import ChoiceCell from '$lib/ui/table/edit/ChoiceCell.svelte';
	import type { EditorContext } from '$lib/ui/table/columns';
	import type { Option } from '$lib/ui/types';
	import { NO_OWNER, moveSentence, type CompanyRow } from './columns';

	let { ctx, reps }: { ctx: EditorContext<CompanyRow>; reps: Option[] } = $props();

	async function chosen(value: string, move: 'down' | 'up' | 'left' | 'right' | 'stay') {
		const to = value === '' ? null : (reps.find((r) => r.value === value)?.label ?? 'the rep');
		const ok = await confirmAction({
			title: moveSentence(ctx.row, to),
			body: ctx.row.people_count > 0 ? 'Everyone at the company moves with it, so each person stays with the company\u2019s owner.' : undefined,
			confirmLabel: to ? `Move to ${to}` : 'Leave with no owner'
		});
		if (!ok) {
			ctx.cancel();
			return;
		}
		ctx.save(value, move === 'up' || move === 'left' ? 'stay' : move);
	}
</script>

<ChoiceCell
	value={ctx.row.owner_id ?? ''}
	options={reps}
	label="Owner, edit"
	emptyLabel={NO_OWNER}
	onsave={(v, m) => void chosen(v, m)}
	oncancel={ctx.cancel}
/>
