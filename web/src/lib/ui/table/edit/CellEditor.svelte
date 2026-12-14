<script lang="ts" generics="Row">
	/**
	 * The editor that opens in a cell: the column's own (`column.editor`, for Status, Owner,
	 * Company, Numbers and Follow-up) or the one for its kind. It calls `onsave(value, move)` and
	 * never writes anything itself; the table saves (`saves.svelte.ts`). Escape anywhere inside
	 * cancels.
	 */
	import { type ColumnDef, type EditorContext, valueOf, textOf } from '../columns';
	import ChoiceCell from './ChoiceCell.svelte';
	import DateCell from './DateCell.svelte';
	import SwitchCell from './SwitchCell.svelte';
	import TextCell from './TextCell.svelte';

	let { column, row, typed = '', onsave, oncancel }: {
		column: ColumnDef<Row>;
		row: Row;
		typed?: string;
		onsave: (value: unknown, move: 'down' | 'up' | 'left' | 'right' | 'stay') => void;
		oncancel: () => void;
	} = $props();

	const raw = $derived(valueOf(column, row));
	const ctx = $derived<EditorContext<Row>>({
		row,
		column,
		value: raw,
		typed,
		save: (v, move = 'down') => onsave(v, move),
		cancel: oncancel
	});
	const name = $derived(`${column.label}, edit`);
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
	class="editor"
	onkeydown={(e) => {
		if (e.key === 'Escape') {
			e.stopPropagation();
			oncancel();
		}
	}}
>
	{#if column.editor}
		{@render column.editor(ctx)}
	{:else if column.kind === 'choice'}
		<ChoiceCell value={raw == null ? '' : String(raw)} options={column.options ?? []} label={name} emptyLabel={column.emptyLabel} {typed} {onsave} {oncancel} />
	{:else if column.kind === 'date'}
		<DateCell value={raw == null ? '' : String(raw)} label={column.label} {onsave} {oncancel} />
	{:else if column.kind === 'yes_no'}
		<SwitchCell value={raw === true} {onsave} />
	{:else}
		<TextCell value={column.kind === 'number' ? (raw == null ? '' : String(raw)) : textOf(column, row)} {typed} label={name} numeric={column.kind === 'number'} {onsave} {oncancel} />
	{/if}
</div>

<style>
	.editor {
		width: 100%;
		min-width: 0;
	}
</style>
