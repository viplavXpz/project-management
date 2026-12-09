<script lang="ts">
	/**
	 * The import lists in priority order: fresh people are taken from the top list first. Drag a
	 * list, or use its Up and Down buttons (both, for the keyboard). Saved at once.
	 */
	import { invalidateAll } from '$app/navigation';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { refusal, saveOrder } from './api';
	import { n } from './counts';
	import { move, moveTo } from './order';
	import type { ListView } from './types';

	let { lists }: { lists: ListView[] } = $props();

	let ids = $derived(lists.map((l) => l.id));
	let order = $state<string[] | null>(null);
	let message = $state('');
	let busy = $state(false);
	let dragging = $state<number | null>(null);
	let announce = $state('');

	const shown = $derived.by(() => {
		const current = order ?? ids;
		const byId = new Map(lists.map((l) => [l.id, l]));
		return current.map((id) => byId.get(id)).filter((l): l is ListView => !!l);
	});

	async function save(next: string[], said: string) {
		if (busy) return;
		busy = true;
		message = '';
		order = next;
		try {
			const res = await saveOrder(fetch, next);
			if (res.ok) {
				announce = said;
				await invalidateAll();
				order = null;
			} else {
				message = await refusal(res);
				order = null;
			}
		} catch {
			message = 'We could not reach the server. Check your connection and try again.';
			order = null;
		} finally {
			busy = false;
		}
	}

	function step(i: number, d: -1 | 1) {
		const current = order ?? ids;
		const next = move(current, i, d);
		if (next === current) return;
		void save(next, `${shown[i]?.name} moved ${d < 0 ? 'up' : 'down'} to place ${i + d + 1} of ${current.length}.`);
	}

	function drop(to: number) {
		if (dragging === null) return;
		const current = order ?? ids;
		const next = moveTo(current, dragging, to);
		const name = shown[dragging]?.name;
		dragging = null;
		if (next !== current) void save(next, `${name} moved to place ${to + 1} of ${current.length}.`);
	}
</script>

<section class="lists" aria-labelledby="lists-h" data-testid="list-order">
	<h2 id="lists-h">Lists</h2>
	<p class="hint">Fresh people are taken from the top list first.</p>
	<FormMessage {message} />
	<p class="sr-only" role="status">{announce}</p>
	{#if shown.length === 0}
		<p class="hint">No lists yet. A list is made by an import.</p>
	{:else}
		<ol>
			{#each shown as l, i (l.id)}
				<li
					draggable="true"
					class:dragging={dragging === i}
					ondragstart={() => (dragging = i)}
					ondragover={(e) => e.preventDefault()}
					ondrop={() => drop(i)}
					ondragend={() => (dragging = null)}
					data-testid="list-row"
				>
					<span class="rank" aria-hidden="true">{i + 1}</span>
					<span class="name">
						<strong>{l.name}</strong>
						<span class="counts">{n(l.people)} {l.people === 1 ? 'person' : 'people'}, {n(l.unassigned)} not given out, {n(l.called)} called, {n(l.meetings)} in meetings</span>
					</span>
					<span class="buttons">
						<button type="button" class="btn quiet" aria-label={`Move ${l.name} up`} aria-disabled={i === 0 || busy ? 'true' : undefined} onclick={() => step(i, -1)} data-testid="list-up">Up</button>
						<button type="button" class="btn quiet" aria-label={`Move ${l.name} down`} aria-disabled={i === shown.length - 1 || busy ? 'true' : undefined} onclick={() => step(i, 1)} data-testid="list-down">Down</button>
					</span>
				</li>
			{/each}
		</ol>
	{/if}
</section>

<style>
	.lists {
		margin-top: var(--space-6);
	}
	h2 {
		margin: 0 0 var(--space-1);
	}
	.hint {
		margin: 0 0 var(--space-3);
		color: var(--text-2);
	}
	ol {
		list-style: none;
		margin: 0;
		padding: 0;
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
	}
	li {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: var(--row);
		padding: var(--space-2) var(--space-4);
		border-bottom: 1px solid var(--border);
		cursor: grab;
	}
	li:last-child {
		border-bottom: 0;
	}
	li.dragging {
		opacity: 0.5;
	}
	.rank {
		color: var(--text-2);
		min-width: 1.5rem;
	}
	.name {
		flex: 1;
		display: grid;
		min-width: 0;
	}
	.counts {
		color: var(--text-2);
		font: var(--t-label);
	}
	.buttons {
		display: flex;
		gap: var(--space-1);
	}
</style>
