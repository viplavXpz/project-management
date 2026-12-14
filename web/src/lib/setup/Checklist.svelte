<script lang="ts">
	/**
	 * The setup checklist in full (spec Part 3; ruling 12): what the person can do now first, then
	 * the server's items in their own group below (not counted: the person cannot fix them), then
	 * what is done, folded away. An open item says what stops working, how serious that is (one of
	 * three plain words), who can fix it, and has the one button that helps: a link to the page
	 * where it is fixed, or "Copy for the person who runs the server" (the message may name the
	 * setting; this page never does). A done item says what is now true, and only a fact it adds.
	 */
	import CopyMessage from '$lib/admin/CopyMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { CHECK } from '$lib/ui/icons';
	import { copyFor, effectOf, groupItems, levelOf, levelWord, linkName, placeOf, shownDetail, title, titleFor, whoOf, type Reachable, type SetupItem } from './setup';

	let { items, reachable, admin = false, from }: { items: SetupItem[]; reachable: Reachable; admin?: boolean; from?: string } = $props();

	const groups = $derived(groupItems(items));
	const serverHeading = $derived(admin ? 'Needs your server person' : 'Needs the owner');
	const serverHelp = $derived(
		admin
			? 'You cannot change these yourself, so they are not in your count. Copy the message and send it to whoever runs your server.'
			: 'Only the owner can change these, so they are not in your count. Copy the message and send it to the owner.'
	);
	let doneOpen = $state(false);
</script>

{#snippet open(item: SetupItem)}
	{@const href = placeOf(item, reachable)}
	{@const link = linkName(item, reachable)}
	<li class="row" data-testid="setup-item" data-id={item.id} data-done="false" data-level={levelOf(item)}>
		<span class="mark" aria-hidden="true"></span>
		<div class="text">
			<h3 class="label">{titleFor(item, admin)}<span class="sr-only">, to do</span></h3>
			<div class="pills">
				<Status kind={levelOf(item) === 'now' ? 'late' : levelOf(item) === 'soon' ? 'at_risk' : 'neutral'} text={levelWord(item)} />
			</div>
			<p class="detail">{item.owner_only ? effectOf(item) : (shownDetail(item) ?? effectOf(item))}</p>
			<p class="who">Who can fix it: {whoOf(item, admin)}</p>
			{#if item.owner_only}
				<CopyMessage
					text={copyFor(item, admin, from)}
					label={admin ? 'Copy for the person who runs the server' : 'Copy a message for the owner'}
					name={title(item)}
				/>
			{:else if link && href}
				<a class="btn quiet" {href}>{item.id === 'google' ? 'Connect Google account' : link}</a>
			{/if}
		</div>
	</li>
{/snippet}

{#if groups.you.length > 0}
	<section aria-labelledby="g-you" data-testid="setup-you">
		<h2 id="g-you" class="group">You can do now</h2>
		<ul class="checklist" data-testid="setup-list">
			{#each groups.you as item (item.id)}{@render open(item)}{/each}
		</ul>
	</section>
{/if}

{#if groups.server.length > 0}
	<section aria-labelledby="g-server" data-testid="setup-server">
		<h2 id="g-server" class="group">{serverHeading}</h2>
		<p class="help">{serverHelp}</p>
		<ul class="checklist">
			{#each groups.server as item (item.id)}{@render open(item)}{/each}
		</ul>
	</section>
{/if}

{#if groups.done.length > 0}
	<section aria-labelledby="g-done" data-testid="setup-done">
		<h2 id="g-done" class="group">
			<button type="button" class="fold" aria-expanded={doneOpen} aria-controls="done-list" onclick={() => (doneOpen = !doneOpen)}>
				Done ({groups.done.length}) <span class="sr-only">{doneOpen ? 'Hide' : 'Show'}</span>
			</button>
		</h2>
		{#if doneOpen}
			<ul class="checklist" id="done-list">
				{#each groups.done as item (item.id)}
					{@const detail = shownDetail(item)}
					<li class="row done" data-testid="setup-item" data-id={item.id} data-done="true">
						<span class="mark" aria-hidden="true"><Icon path={CHECK} size={14} /></span>
						<div class="text">
							<h3 class="label">{title(item)}<span class="sr-only">, done</span></h3>
							{#if detail}<p class="detail">{detail}</p>{/if}
						</div>
					</li>
				{/each}
			</ul>
		{/if}
	</section>
{/if}

<style>
	section {
		margin: 0 0 var(--space-6);
	}
	.group {
		margin: 0 0 var(--space-2);
		font: var(--t-head);
		color: var(--text-strong);
	}
	.help {
		margin: 0 0 var(--space-3);
		color: var(--text-2);
	}
	.fold {
		min-height: var(--hit);
		padding: 0;
		border: 0;
		background: none;
		font: inherit;
		color: inherit;
		cursor: pointer;
	}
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
	.who {
		margin: 0;
		overflow-wrap: anywhere;
	}
	.who {
		color: var(--text-2);
	}
	.text :global(.btn) {
		margin-top: var(--space-1);
	}
</style>
