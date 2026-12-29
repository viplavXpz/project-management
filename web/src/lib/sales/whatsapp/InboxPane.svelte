<script lang="ts">
	/**
	 * The right-hand side of the Inbox: one person with everything that waits on them, the way to
	 * answer on each channel, and Done (with 8 seconds to Undo). An unassigned person must be
	 * claimed before anyone writes; only one rep can claim.
	 */
	import { invalidate } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import EmailTab from '../google/EmailTab.svelte';
	import Tabs from '$lib/ui/Tabs.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { CHANNEL_LABEL, seenAtFor } from './inbox';
	import MissedCallPane from './MissedCallPane.svelte';
	import WhatsAppTab from './WhatsAppTab.svelte';
	import type { InboxChannel, InboxItem } from './types';

	let { item, onresolved }: { item: InboxItem; onresolved: (personId: string) => void } = $props();

	let busy = $state(false);
	let chosen = $state<InboxChannel | undefined>();

	const tabs = $derived(item.channels.map((c) => ({ value: c.channel, label: CHANNEL_LABEL[c.channel] })));
	const open = $derived(chosen && item.channels.some((c) => c.channel === chosen) ? chosen : item.channels[0]?.channel);

	async function undo(token: string) {
		const res = await sendJson(fetch, 'POST', '/api/sales/inbox/undo', { undo_token: token });
		if (!res.ok) toast('It is too late to undo that.', 'warning');
		await invalidate('app:sales_inbox');
	}

	async function done() {
		busy = true;
		try {
			const res = await sendJson(fetch, 'POST', `/api/sales/inbox/${item.person_id}/done`, { seen_at: seenAtFor(item) });
			if (!res.ok) throw new Error('done');
			const out = (await res.json()) as { cleared: InboxChannel[]; undo_token: string | null };
			if (out.undo_token) {
				const token = out.undo_token;
				toast('Marked as done', { undo: () => void undo(token) });
				onresolved(item.person_id);
			} else {
				toast('A newer message came in, so this stays in your Inbox.', 'warning');
			}
			await invalidate('app:sales_inbox');
		} catch {
			toast('We could not mark that as done. Try again.', 'error');
		} finally {
			busy = false;
		}
	}

	async function claim() {
		busy = true;
		try {
			const res = await sendJson(fetch, 'POST', `/api/sales/inbox/${item.person_id}/claim`);
			if (res.status === 409) toast('Someone else has just claimed this lead.', 'warning');
			else if (!res.ok) throw new Error('claim');
			else toast('This lead is yours now.');
			await invalidate('app:sales_inbox');
		} catch {
			toast('We could not claim that. Try again.', 'error');
		} finally {
			busy = false;
		}
	}
</script>

<section class="pane" aria-label={`${item.name}`} data-testid="inbox-pane">
	<header>
		<div>
			<h2>{item.name}</h2>
			{#if item.company_name}<p class="muted">{item.company_name}</p>{/if}
		</div>
		<div class="actions">
			{#if !item.unassigned}<a class="btn quiet" href={`/sales/people/${item.person_id}`}>Open lead</a>{/if}
			{#if item.unassigned}
				<button type="button" class="btn" disabled={busy} onclick={claim} data-testid="inbox-claim">Claim</button>
			{:else}
				<button type="button" class="btn quiet" disabled={busy} onclick={done} data-testid="inbox-done">Done</button>
			{/if}
		</div>
	</header>

	{#if item.unassigned}
		<div class="claim">
			<p>Nobody has this lead yet. Claim them to reply.</p>
			{#if item.preview}<p class="preview">“{item.preview}”</p>{/if}
		</div>
	{:else if item.channels.length > 1}
		<Tabs value={open} {tabs} label="Waiting on" onValueChange={(v) => (chosen = v as InboxChannel)}>
			{#snippet panel(tab)}
				{@render body(tab as InboxChannel)}
			{/snippet}
		</Tabs>
	{:else if open}
		{@render body(open)}
	{/if}
</section>

{#snippet body(channel: InboxChannel)}
	{#if channel === 'whatsapp'}
		<WhatsAppTab personId={item.person_id} />
	{:else if channel === 'email'}
		<EmailTab personId={item.person_id} />
	{:else}
		<MissedCallPane {item} />
	{/if}
{/snippet}

<style>
	.pane {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
	}
	header {
		display: flex;
		justify-content: space-between;
		align-items: flex-start;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	h2 {
		margin: 0;
		font: var(--t-head);
		color: var(--text-strong);
	}
	p {
		margin: 0;
	}
	.actions {
		display: flex;
		gap: var(--space-2);
	}
	.claim {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
	}
	.preview {
		color: var(--text-2);
	}
	/* Beside the list the pane is as tall as the window allows: the conversation scrolls, the reply
	   box stays at its foot. On a phone the page scrolls, as before. */
	@media (min-width: 52.01rem) {
		.pane {
			flex: 1;
			min-height: 0;
			overflow-y: auto;
		}
		header {
			flex: none;
		}
		.pane :global([data-tabs-root]),
		.pane :global(.ui-tabs__panel[data-state='active']) {
			display: flex;
			flex-direction: column;
			flex: 1;
			min-height: 0;
		}
		.pane :global(.wa),
		.pane :global(.email) {
			flex: 1;
			min-height: 0;
		}
		.pane :global(.wa) {
			overflow-y: auto;
		}
		.pane :global(.wa .thread) {
			flex: 1 1 0;
			min-height: 6rem;
			max-height: none;
		}
		/* Many templates scroll in their own room, never pushing the conversation away. */
		.pane :global(.wa > .composer) {
			flex: none;
			max-height: 60%;
			overflow-y: auto;
		}
		.pane :global(.email) {
			display: flex;
			flex-direction: column;
			gap: var(--space-2);
			overflow-y: auto;
		}
		.pane :global(.email > *) {
			flex: none;
		}
		.pane :global(.email > .history) {
			flex: 1 1 0;
			min-height: 6rem;
			overflow-y: auto;
		}
	}
</style>
