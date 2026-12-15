<script lang="ts" generics="Row">
	/**
	 * Every column with a tick each. The ones that show can be dragged by their handle to a new
	 * place, or moved with the up and down buttons (the keyboard's way). A search box finds a column
	 * in a long list, and "Reset to default" puts back the columns the table starts with. Name
	 * stays first and says so ("always shown"); a greyed arrow needs no other explanation.
	 */
	import Icon from '../Icon.svelte';
	import { CHEVRON_DOWN, CHEVRON_UP } from '../icons';
	import { type ColumnDef, dropOn, moveId, shownIds } from './columns';
	import { type View, builtIn, hideColumn, reorder, showColumn } from './view';

	let { columns, view, onchange }: {
		columns: ColumnDef<Row>[];
		view: View;
		onchange: (view: View) => void;
	} = $props();

	const shown = $derived(shownIds(columns, view.columns.map((c) => c.id)));
	const hidden = $derived(columns.filter((c) => !c.filterOnly && !shown.includes(c.id)).map((c) => c.id));
	const rows = $derived([...shown, ...hidden]);
	const by = (id: string) => columns.find((c) => c.id === id)!;
	let search = $state('');
	const found = $derived.by(() => {
		const q = search.trim().toLowerCase();
		return q ? rows.filter((id) => by(id).label.toLowerCase().includes(q)) : rows;
	});
	const isDefault = $derived(JSON.stringify(shown) === JSON.stringify(shownIds(columns, builtIn('', columns).columns.map((c) => c.id))));

	function toggle(id: string, on: boolean) {
		onchange(on ? showColumn(view, id) : hideColumn(view, id, columns));
	}
	function move(id: string, delta: -1 | 1) {
		onchange(reorder(view, moveId(shown, id, delta)));
	}
	function reset() {
		search = '';
		onchange({ ...view, columns: builtIn('', columns).columns });
	}
	const canUp = (id: string) => shown.indexOf(id) > 0 && !by(shown[shown.indexOf(id) - 1]).alwaysShown;
	const canDown = (id: string) => shown.indexOf(id) >= 0 && shown.indexOf(id) < shown.length - 1 && !by(id).alwaysShown;

	// Drag a handle onto another shown column: it takes that place.
	let over = $state<string | null>(null);
	const movable = (id: string) => shown.includes(id) && !by(id).alwaysShown;
</script>

<div class="panel">
	<input class="input" type="search" placeholder="Find a column" aria-label="Find a column" bind:value={search} data-testid="columns-search" />
	<ul class="list" aria-label="Columns">
		{#each found as id (id)}
			{@const c = by(id)}
			{@const on = shown.includes(id)}
			<li
				class="row"
				class:over={over === id}
				ondragover={(e) => {
					if (!movable(id)) return;
					e.preventDefault();
					over = id;
				}}
				ondragleave={() => (over = over === id ? null : over)}
				ondrop={(e) => {
					e.preventDefault();
					over = null;
					const from = e.dataTransfer?.getData('text/plain');
					if (from && movable(id) && movable(from)) onchange(reorder(view, dropOn(shown, from, id)));
				}}
			>
				{#if on && !c.alwaysShown}
					<!-- svelte-ignore a11y_no_static_element_interactions -->
					<span
						class="grip"
						draggable="true"
						ondragstart={(e) => e.dataTransfer?.setData('text/plain', id)}
						title="Drag to move"
						data-testid={`col-grip-${id}`}
					>
						<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" fill="currentColor"><circle cx="6" cy="4" r="1.2" /><circle cx="10" cy="4" r="1.2" /><circle cx="6" cy="8" r="1.2" /><circle cx="10" cy="8" r="1.2" /><circle cx="6" cy="12" r="1.2" /><circle cx="10" cy="12" r="1.2" /></svg>
					</span>
				{:else}
					<span class="grip none" aria-hidden="true"></span>
				{/if}
				<label class="check grow">
					<input type="checkbox" checked={on} disabled={c.alwaysShown} onchange={(e) => toggle(id, e.currentTarget.checked)} data-testid={`col-toggle-${id}`} />
					<span>{c.label}</span>
					{#if c.alwaysShown}<span class="note">always shown</span>{/if}
				</label>
				{#if on && !c.alwaysShown}
					<button type="button" class="btn icon" aria-label={`Move ${c.label} up`} aria-disabled={!canUp(id)} onclick={() => canUp(id) && move(id, -1)}><Icon path={CHEVRON_UP} /></button>
					<button type="button" class="btn icon" aria-label={`Move ${c.label} down`} aria-disabled={!canDown(id)} onclick={() => canDown(id) && move(id, 1)}><Icon path={CHEVRON_DOWN} /></button>
				{/if}
			</li>
		{:else}
			<li class="note none-found">No column called that.</li>
		{/each}
	</ul>
	<div class="foot">
		<button type="button" class="btn text" onclick={reset} aria-disabled={isDefault} data-testid="columns-reset">Reset to default</button>
	</div>
</div>

<style>
	.panel {
		display: grid;
		gap: var(--space-2);
		min-width: 280px;
	}
	.list {
		display: grid;
		gap: 0;
		margin: 0;
		padding: 0;
		list-style: none;
		max-height: min(52vh, 420px);
		overflow-y: auto;
		/* The list is taller than its box on a long table: the last row fades, so more is seen to be there. */
		mask-image: linear-gradient(to bottom, #000 calc(100% - 28px), transparent);
		padding-bottom: var(--space-4);
	}
	.row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-1);
	}
	.row.over {
		outline: 2px solid var(--focus);
		outline-offset: -2px;
	}
	.grow {
		flex: 1;
	}
	.grip {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		flex: none;
		width: 24px;
		min-height: var(--hit);
		color: var(--text-2);
		cursor: grab;
	}
	.grip.none {
		cursor: default;
	}
	.grip:hover {
		color: var(--text-strong);
	}
	.note {
		color: var(--text-2);
		font: var(--t-label);
	}
	.none-found {
		margin: 0;
		padding: var(--space-3);
	}
	.foot {
		display: flex;
		justify-content: flex-end;
	}
</style>
