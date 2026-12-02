<script lang="ts">
	/**
	 * "Needs you · n" in the orange box, then, muted, "Waiting for your client lead" for what the
	 * person cannot act on here (Plan 6 D3, D15). Items and order come from the server.
	 */
	import NeedCard from './NeedCard.svelte';
	import { splitNeeds } from './home';
	import { waitingHeading } from './needs';
	import type { NeedItem } from './types';

	let { items, today }: { items: NeedItem[]; today: string } = $props();
	const groups = $derived(splitNeeds(items));
</script>

{#if groups.act.length > 0}
	<section id="needs-you" class="needs" aria-labelledby="needs-h">
		<h2 id="needs-h">Needs you · {groups.act.length}</h2>
		<ul>
			{#each groups.act as item (item.key)}
				<NeedCard {item} {today} />
			{/each}
		</ul>
	</section>
{/if}

{#if groups.waiting.length > 0}
	<section id="waiting-for-lead" class="waiting" aria-labelledby="waiting-h">
		<h2 id="waiting-h">{waitingHeading(groups.waiting)} · {groups.waiting.length}</h2>
		<ul>
			{#each groups.waiting as item (item.key)}
				<NeedCard {item} {today} muted />
			{/each}
		</ul>
	</section>
{/if}

<style>
	section {
		margin-top: var(--space-5);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	/* The orange box: it has a heading and a count, so it is not colour alone. */
	.needs {
		background: var(--surface-1);
		border-radius: var(--radius-card);
		padding: var(--space-4);
	}
	.needs h2 {
		color: var(--text-strong);
		margin-top: 0;
	}
	.waiting h2 {
		color: var(--text-2);
		font-size: 15px;
	}
</style>
