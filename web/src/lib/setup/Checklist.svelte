<script lang="ts">
	/**
	 * The setup checklist in full (spec Part 3): one row per item, a tick when it is done and an
	 * open circle when it is not (the shape says it, and the words for a screen reader, never the
	 * colour alone). Open: its title says what to do, the line under it what is missing and why, and
	 * its place: a link named for the page ("Open Calling") when the person may open it, or, for
	 * what only the server's owner can change, that sentence and no link. Done: its title says what
	 * is true, and nothing else but a line that adds a fact ("14 people are active in the studio.").
	 */
	import Icon from '$lib/ui/Icon.svelte';
	import { CHECK } from '$lib/ui/icons';
	import { OWNER_ONLY, linkName, ownerLine, placeOf, shownDetail, title, type Reachable, type SetupItem } from './setup';

	let { items, reachable }: { items: SetupItem[]; reachable: Reachable } = $props();
</script>

<ul class="checklist" data-testid="setup-list">
	{#each items as item (item.id)}
		{@const href = placeOf(item, reachable)}
		{@const link = linkName(item, reachable)}
		{@const detail = shownDetail(item)}
		<li class="row" class:done={item.done} data-testid="setup-item" data-id={item.id} data-done={item.done}>
			<span class="mark" aria-hidden="true">{#if item.done}<Icon path={CHECK} size={14} />{/if}</span>
			<div class="text">
				<h2 class="label">{title(item)}<span class="sr-only">{item.done ? ', done' : ', to do'}</span></h2>
				{#if detail}<p class="detail">{detail}</p>{/if}
				{#if ownerLine(item)}
					<p class="owner">{OWNER_ONLY}</p>
				{:else if link && href && !item.done}
					<a class="btn quiet" href={href}>{link}</a>
				{/if}
			</div>
		</li>
	{/each}
</ul>

<style>
	.checklist {
		margin: 0;
		padding: 0;
		list-style: none;
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.row {
		display: flex;
		align-items: flex-start;
		gap: var(--space-3);
		padding: var(--space-4);
	}
	.row + .row {
		border-top: 1px solid var(--border);
	}
	/* An open circle to do; a filled one with a tick when done. */
	.mark {
		display: grid;
		place-items: center;
		flex: none;
		width: 22px;
		height: 22px;
		margin-top: 1px;
		border: 2px solid var(--control-line);
		border-radius: 50%;
		color: var(--bg);
	}
	.done .mark {
		border-color: var(--success);
		background: var(--success);
	}
	.text {
		display: grid;
		gap: var(--space-1);
		justify-items: start;
		min-width: 0;
	}
	.label {
		margin: 0;
		color: var(--text-strong);
		font: var(--t-strong);
	}
	.detail,
	.owner {
		margin: 0;
		overflow-wrap: anywhere;
	}
	.owner {
		color: var(--text-2);
	}
	.text :global(.btn) {
		margin-top: var(--space-1);
	}
</style>
