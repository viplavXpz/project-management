<script lang="ts">
	/**
	 * The Unassigned tray (D2): open milestones without tasks and without anyone assigned, and open
	 * unassigned tasks. One short strip above the rows: four items, then "30 more", so a long tray
	 * never pushes the rows off the screen. An item opens its details; on a fine pointer it can be
	 * dragged onto a person's row to assign it. Nothing is drawn when nothing waits.
	 */
	import { formatRange } from './dates';
	import type { DragController } from './drag.svelte';
	import type { BarModel, TrayGroup } from './layout';

	let {
		groups,
		onopen,
		drag,
		personView = false
	}: {
		groups: TrayGroup[];
		onopen: (bar: BarModel, el: HTMLElement) => void;
		/** Drag an item onto a person's row to assign it (by person only). */
		drag?: DragController;
		personView?: boolean;
	} = $props();

	const LIMIT = 4;
	let showAll = $state(false);
	const all = $derived(groups.flatMap((g) => g.items.map((item) => ({ item, project: g.name }))));
	const count = $derived(all.length);
	const shown = $derived(showAll ? all : all.slice(0, LIMIT));
</script>

{#if count > 0}
	<section class="tray" class:drop={drag?.target?.kind === 'tray'} aria-labelledby="tray-heading" data-tray-drop>
		<h2 id="tray-heading">Unassigned: {count} {count === 1 ? 'job has' : 'jobs have'} nobody to do {count === 1 ? 'it' : 'them'}</h2>
		<ul>
			{#each shown as { item, project } (item.key)}
				<li>
					<button
						type="button"
						class="item"
						data-tray-item={item.id}
						class:draggable={!!drag && personView && item.canAssign}
						onpointerdown={(e) => {
							if (drag && personView && item.canAssign) drag.press(e, item, 'shift', null, true);
						}}
						onclick={(e) => {
							if (!drag?.suppressClick) onopen(item, e.currentTarget);
						}}
					>
						<span class="name">{item.name}</span>
						<span class="meta">{project}, {formatRange(item.start, item.end)}</span>
						{#if item.canAssign}<span class="assign">Assign</span>{/if}
					</button>
				</li>
			{/each}
			{#if count > LIMIT}
				<li>
					<button type="button" class="btn quiet small" aria-expanded={showAll} onclick={() => (showAll = !showAll)} data-testid="tray-more">
						{showAll ? 'Show fewer' : `${count - LIMIT} more`}
					</button>
				</li>
			{/if}
		</ul>
	</section>
{/if}

<style>
	.tray {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-4);
		margin: 0 0 var(--space-4);
	}
	h2 {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	h2 {
		color: var(--text-strong);
		font-weight: 600;
	}
	.assign {
		font: var(--t-tiny);
		color: var(--text-strong);
		text-decoration: underline;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.item {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		min-height: var(--hit);
		padding: var(--space-1) var(--space-3);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-input);
		background: transparent;
		color: var(--text);
		font: var(--t-label);
		text-align: left;
		cursor: pointer;
	}
	.tray.drop {
		outline: 2px solid var(--focus);
	}
	.item.draggable {
		cursor: grab;
	}
	@media (pointer: fine) {
		.item.draggable {
			touch-action: none;
		}
	}
	.name {
		color: var(--text-strong);
		font-weight: 600;
	}
	.meta {
		font: var(--t-tiny);
		color: var(--text-2);
	}
</style>
