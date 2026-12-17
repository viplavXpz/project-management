<script lang="ts">
	/**
	 * "Possible duplicates": companies of one name, for the sales lead and Admin. Each group lists its
	 * companies (links to their pages) and "Merge…", which keeps the client (else the oldest).
	 */
	import { invalidateAll } from '$app/navigation';
	import type { components } from '$lib/api/schema';
	import { stageText } from './company';
	import { keepOf } from './merge';
	import MergeDialog from './MergeDialog.svelte';

	type Group = components['schemas']['DuplicateGroup'];

	let { groups, onmerged }: { groups: Group[]; onmerged?: () => void | Promise<void> } = $props();

	let open = $state(false);
	let pair = $state<{ keep: { id: string; name: string }; remove: { id: string; name: string } }>({ keep: { id: '', name: '' }, remove: { id: '', name: '' } });

	/** The company to keep (the client, else the first listed) and the next one to fold into it. */
	function ask(g: Group) {
		const keep = g.companies.reduce((a, b) => keepOf(a, b));
		const remove = g.companies.find((c) => c.id !== keep.id);
		if (!remove) return;
		pair = { keep: { id: keep.id, name: keep.name }, remove: { id: remove.id, name: remove.name } };
		open = true;
	}
</script>

{#if groups.length > 0}
	<section class="dupes" aria-labelledby="dupes-h" data-testid="duplicates">
		<h2 id="dupes-h" class="label">Possible duplicates <span class="num">{groups.length}</span></h2>
		<ul>
			{#each groups as g (g.companies.map((c) => c.id).join())}
				<li class="group" data-testid="duplicate-group">
					<span class="names">
						{#each g.companies as c, i (c.id)}{i > 0 ? ', ' : ''}<a href="/companies/{c.id}">{c.name}</a> <span class="muted">({stageText(c)})</span>{/each}
					</span>
					<button type="button" class="btn quiet" onclick={() => ask(g)} data-testid="duplicate-merge" aria-label="Merge {g.name}">Merge…</button>
				</li>
			{/each}
		</ul>
	</section>
{/if}

<MergeDialog
	bind:open
	keep={pair.keep}
	remove={pair.remove}
	onmerged={async () => {
		await invalidateAll();
		await onmerged?.();
	}}
/>

<style>
	.dupes {
		margin: 0 0 var(--space-5);
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-s);
	}
	.label {
		margin: 0 0 var(--space-2);
		font: var(--t-label);
		color: var(--text-2);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.group {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		padding: var(--space-2) 0;
		border-top: 1px solid var(--border);
	}
	.group:first-child {
		border-top: 0;
	}
	.names {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.muted {
		color: var(--text-2);
	}
</style>
