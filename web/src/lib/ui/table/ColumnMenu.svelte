<script lang="ts" generics="Row">
	/**
	 * A heading's small menu: Sort, "Filter by this column", "Hide column", and the keyboard's way
	 * to a column's width ("Wider", "Narrower"). Every one of them also exists elsewhere (the
	 * heading's own click, the Columns list), so the menu is a shortcut, never the only way.
	 */
	import Icon from '../Icon.svelte';
	import Menu from '../Menu.svelte';
	import { CHEVRON_DOWN } from '../icons';
	import type { MenuEntry } from '../types';
	import type { ColumnDef } from './columns';
	import type { ViewSort } from './view';

	let { column, sort, sortEnabled, canHide, onsort, onfilter, onhide, onwider, onnarrower }: {
		column: ColumnDef<Row>;
		sort: ViewSort | null;
		/** The table sorts at all (Today does not). */
		sortEnabled: boolean;
		canHide: boolean;
		onsort: (dir: 'asc' | 'desc' | null) => void;
		onfilter: () => void;
		onhide: () => void;
		onwider: () => void;
		onnarrower: () => void;
	} = $props();

	const mine = $derived(sort?.column === column.id ? sort.dir : null);
	const items = $derived.by<MenuEntry[]>(() => {
		const out: MenuEntry[] = [];
		if (column.reason) out.push({ type: 'label', label: column.reason }, { type: 'separator' });
		if (sortEnabled && column.sortable) {
			out.push({ label: mine === 'asc' ? 'Sort A to Z (current)' : 'Sort A to Z (lowest first)', onselect: () => onsort('asc'), disabled: mine === 'asc' });
			out.push({ label: mine === 'desc' ? 'Sort Z to A (current)' : 'Sort Z to A (highest first)', onselect: () => onsort('desc'), disabled: mine === 'desc' });
			if (mine) out.push({ label: 'Remove the sort', onselect: () => onsort(null) });
			out.push({ type: 'separator' });
		}
		if (column.filterable) out.push({ label: 'Filter by this column', onselect: onfilter });
		out.push({ label: 'Wider', onselect: onwider });
		out.push({ label: 'Narrower', onselect: onnarrower });
		if (canHide) {
			out.push({ type: 'separator' });
			out.push({ label: 'Hide column', onselect: onhide });
		}
		return out;
	});
</script>

<Menu label={`Menu for ${column.label}`} {items} align="end">
	{#snippet trigger({ props })}
		<button {...props} type="button" class="menu-btn" tabindex={-1} data-head-key data-testid={`col-menu-${column.id}`}><Icon path={CHEVRON_DOWN} size={16} /></button>
	{/snippet}
</Menu>

<style>
	.menu-btn {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		min-width: 28px;
		min-height: 28px;
		padding: 0;
		border: 0;
		border-radius: var(--radius-s);
		background: transparent;
		color: var(--text-2);
		cursor: pointer;
	}
	.menu-btn:hover,
	.menu-btn[data-state='open'] {
		background: var(--surface-3);
		color: var(--text-strong);
	}
</style>
