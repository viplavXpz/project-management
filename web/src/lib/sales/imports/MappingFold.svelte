<script lang="ts">
	/**
	 * The column mapping, folded: "All 23 columns recognised · Check". It opens by itself only when a
	 * column was not recognised (or the file cannot start as read); otherwise the person need not look.
	 */
	import { untrack } from 'svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CHEVRON_DOWN, CHEVRON_RIGHT } from '$lib/ui/icons';
	import MappingTable from './MappingTable.svelte';
	import { mappingStartsOpen, mappingSummary } from './mapping';
	import type { ImportColumn, Mapping } from './types';

	let { columns, mapping = $bindable() }: { columns: ImportColumn[]; mapping: Mapping } = $props();

	// The first reading decides; the person's own choice after that is kept.
	let open = $state(untrack(() => mappingStartsOpen(columns)));
	const id = $props.id();
</script>

<section class="fold" aria-labelledby="{id}-h" data-testid="mapping-fold">
	<div class="head">
		<h3 id="{id}-h">Columns</h3>
		<span class="said" data-testid="mapping-summary">{mappingSummary(columns)}</span>
		<span class="gap"></span>
		<button type="button" class="btn text" aria-expanded={open} aria-controls="{id}-body" onclick={() => (open = !open)} data-testid="mapping-toggle">
			<Icon path={open ? CHEVRON_DOWN : CHEVRON_RIGHT} size={16} />{open ? 'Hide' : 'Check'}
		</button>
	</div>
	<div id="{id}-body" class="body" hidden={!open}>
		<MappingTable {columns} bind:mapping />
	</div>
</section>

<style>
	.fold {
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
		overflow: clip;
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-3);
		min-height: var(--hit);
		padding: 0 var(--space-4);
	}
	h3 {
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.said {
		color: var(--text-2);
	}
	.gap {
		flex: 1;
	}
	[hidden] {
		display: none;
	}
	.body {
		padding: 0 var(--space-4) var(--space-3);
	}
</style>
