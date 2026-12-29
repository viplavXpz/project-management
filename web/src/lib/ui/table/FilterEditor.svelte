<script lang="ts" generics="Row">
	/**
	 * Add or change one filter: choose a column, then a condition, then the values for its kind
	 * (text: a box; choice: ticks, with a search above 12; date: day pickers; number: boxes; yes/no:
	 * nothing more). The button says why it cannot be pressed until the values are complete.
	 */
	import ActionButton from '../ActionButton.svelte';
	import DatePicker from '../DatePicker.svelte';
	import Field from '../Field.svelte';
	import Select from '../Select.svelte';
	import ColumnPicker from './ColumnPicker.svelte';
	import { type ColumnDef, conditionsFor, valuesComplete, valuesNeeded } from './columns';
	import { NONE, type ViewFilter } from './view';

	let { columns, initial = null, column: presetColumn, onapply, oncancel }: {
		/** The columns a filter can be put on. */
		columns: ColumnDef<Row>[];
		/** A filter being changed. */
		initial?: ViewFilter | null;
		/** Start on this column ("Filter by this column"). */
		column?: string;
		onapply: (filter: ViewFilter) => void;
		oncancel: () => void;
	} = $props();

	const filterable = $derived(columns.filter((c) => c.filterable));
	// Mounted fresh (`{#key}`) each time it opens, so the first props are the intended start.
	// svelte-ignore state_referenced_locally
	let colId = $state(initial?.column ?? presetColumn ?? columns.find((c) => c.filterable)?.id ?? '');
	const def = $derived(filterable.find((c) => c.id === colId));
	// svelte-ignore state_referenced_locally
	let cond = $state(initial?.cond ?? '');
	// svelte-ignore state_referenced_locally
	let values = $state<string[]>(initial ? [...initial.values] : []);
	let search = $state('');

	// The first condition of the kind, until one is chosen.
	$effect(() => {
		if (def && !conditionsFor(def.kind).some((c) => c.id === cond)) {
			cond = conditionsFor(def.kind)[0].id;
			values = [];
		}
	});

	function pickColumn(id: string) {
		colId = id;
		cond = '';
		values = [];
		search = '';
	}
	function pickCond(id: string) {
		cond = id;
		values = [];
	}

	const need = $derived(def ? valuesNeeded(def.kind, cond) : 0);
	const complete = $derived(def ? valuesComplete(def.kind, cond, values) : false);
	const choices = $derived.by(() => {
		if (!def || def.kind !== 'choice') return [];
		const all = [...(def.options ?? [])];
		if (def.emptyLabel) all.push({ value: NONE, label: def.emptyLabel });
		const q = search.trim().toLowerCase();
		return q ? all.filter((o) => o.label.toLowerCase().includes(q)) : all;
	});
	const many = $derived((def?.options?.length ?? 0) > 12);

	function toggle(v: string, on: boolean) {
		values = on ? [...values, v] : values.filter((x) => x !== v);
	}
	function setAt(i: number, v: string) {
		const next = [...values];
		while (next.length <= i) next.push('');
		next[i] = v;
		values = next;
	}
	function apply() {
		if (!def || !complete) return;
		onapply({ column: def.id, cond, values: values.filter((v) => v.trim() !== '').map((v) => (def.kind === 'text' ? v.trim() : v)) });
	}
</script>

<form class="editor" onsubmit={(e) => { e.preventDefault(); apply(); }}>
	<Field label="Column" width="full">
		{#snippet children(a)}
			<ColumnPicker value={colId} columns={filterable} onpick={pickColumn} {...a.kit} />
		{/snippet}
	</Field>

	{#if def}
		<Field label="Condition" width="full">
			{#snippet children(a)}
				<Select value={cond} options={conditionsFor(def.kind).map((c) => ({ value: c.id, label: c.label }))} onValueChange={pickCond} {...a.kit} />
			{/snippet}
		</Field>

		{#if def.kind === 'text' && need === 1}
			<Field label="Text" width="full">
				{#snippet children(a)}
					<input class="input" type="text" maxlength="80" value={values[0] ?? ''} oninput={(e) => setAt(0, e.currentTarget.value)} {...a.input} data-testid="filter-text" />
				{/snippet}
			</Field>
		{:else if def.kind === 'choice' && need === 'many'}
			<fieldset class="choices">
				<legend>{def.label}</legend>
				{#if many}
					<input class="input" type="search" placeholder="Search" aria-label={`Search ${def.label}`} bind:value={search} />
				{/if}
				<div class="list">
					{#each choices as o (o.value)}
						<label class="check"><input type="checkbox" checked={values.includes(o.value)} onchange={(e) => toggle(o.value, e.currentTarget.checked)} /> <span>{o.label}</span></label>
					{:else}
						<p class="none">No match</p>
					{/each}
				</div>
			</fieldset>
		{:else if def.kind === 'date' && (need === 1 || need === 2)}
			<div class="pair">
				<Field label={need === 2 ? 'From' : 'Day'} width="date">
					{#snippet children(a)}
						<DatePicker value={values[0] ?? ''} label={need === 2 ? 'From' : 'Day'} onValueChange={(v) => setAt(0, v)} {...a.kit} />
					{/snippet}
				</Field>
				{#if need === 2}
					<Field label="To" width="date">
						{#snippet children(a)}
							<DatePicker value={values[1] ?? ''} label="To" onValueChange={(v) => setAt(1, v)} {...a.kit} />
						{/snippet}
					</Field>
				{/if}
			</div>
		{:else if def.kind === 'number' && (need === 1 || need === 2)}
			<div class="pair">
				<Field label={need === 2 ? 'From' : 'Number'} width="date">
					{#snippet children(a)}
						<input class="input" type="number" min="0" max="1000000" step="1" value={values[0] ?? ''} oninput={(e) => setAt(0, e.currentTarget.value)} {...a.input} data-testid="filter-number" />
					{/snippet}
				</Field>
				{#if need === 2}
					<Field label="To" width="date">
						{#snippet children(a)}
							<input class="input" type="number" min="0" max="1000000" step="1" value={values[1] ?? ''} oninput={(e) => setAt(1, e.currentTarget.value)} {...a.input} />
						{/snippet}
					</Field>
				{/if}
			</div>
		{/if}
	{/if}

	<div class="actions">
		<ActionButton
			action={{
				label: initial ? 'Change filter' : 'Add filter',
				onclick: apply,
				reason: complete ? undefined : need === 'many' ? 'Choose at least one.' : 'Fill in the value first.',
				testid: 'filter-apply'
			}}
		/>
		<!-- The kit's Cancel, as in a dialog's actions row (round 5, ui S12). -->
		<button type="button" class="btn quiet" onclick={oncancel}>Cancel</button>
	</div>
</form>

<style>
	/* As wide as the popover's room and no wider (UI round 2, no. 13: 360 px in a popover with
	   352 px inside ran the fields to its right edge); the fields fill it. */
	.editor {
		display: grid;
		gap: var(--space-3);
		width: min(352px, 82vw);
		max-width: 100%;
	}
	.editor :global(.fld),
	.editor :global(.input),
	.editor :global(.ui-field) {
		width: 100%;
		max-width: 100%;
	}
	.choices {
		display: grid;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		border: 0;
		min-width: 0;
	}
	.choices legend {
		padding: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.list {
		display: grid;
		max-height: 240px;
		overflow-y: auto;
	}
	.pair {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
	}
	.none {
		margin: 0;
		color: var(--text-2);
	}
</style>
