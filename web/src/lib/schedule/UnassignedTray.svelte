<script lang="ts">
	/**
	 * The Unassigned tray (D2): open milestones without tasks and without anyone assigned, and
	 * open unassigned tasks, grouped by project. A collapsible panel under the rows. In S1 an
	 * item opens its details; S2 lets it be dragged onto a person.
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

	let expanded = $state(true);
	const count = $derived(groups.reduce((n, g) => n + g.items.length, 0));
</script>

<section class="tray" class:drop={drag?.target?.kind === 'tray'} aria-labelledby="tray-heading" data-tray-drop>
	<h2 id="tray-heading">
		<button
			type="button"
			class="toggle"
			aria-expanded={expanded}
			aria-controls="tray-body"
			onclick={() => (expanded = !expanded)}
		>
			<span aria-hidden="true">{expanded ? '▾' : '▸'}</span> Unassigned ({count})
		</button>
	</h2>
	<div id="tray-body" hidden={!expanded}>
		{#if count === 0}
			<p class="muted">Everything in these dates has someone on it.</p>
		{:else}
			{#each groups as g (g.projectId)}
				<div class="group">
					<h3>{g.code} · {g.name}</h3>
					<ul>
						{#each g.items as item (item.key)}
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
									<span class="muted">{item.kind === 'task' ? 'Task' : 'Milestone'} · {formatRange(item.start, item.end)}</span>
								</button>
							</li>
						{/each}
					</ul>
				</div>
			{/each}
		{/if}
	</div>
</section>

<style>
	.tray {
		margin-top: var(--space-4);
		padding: var(--space-3) var(--space-4);
		background: var(--surface-1);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
	}
	h2 {
		margin: 0;
		font-size: 1rem;
	}
	h3 {
		margin: var(--space-3) 0 var(--space-1);
		font-size: 0.9rem;
	}
	.toggle {
		min-height: 44px;
		padding: 0;
		border: 0;
		background: none;
		color: var(--text-strong);
		font: inherit;
		font-weight: 700;
		cursor: pointer;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.item {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		min-height: 44px;
		padding: var(--space-1) var(--space-3);
		border: 1px dashed var(--text-2);
		border-radius: var(--radius-input);
		background: var(--surface-2);
		color: var(--text);
		font: inherit;
		font-size: 0.85rem;
		text-align: left;
		cursor: pointer;
	}
	.tray.drop {
		outline: 2px solid var(--accent);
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
</style>
