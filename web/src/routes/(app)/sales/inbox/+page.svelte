<script lang="ts">
	/**
	 * The Inbox (design §8.6): one place for replies, oldest waiting first. The list is on the left
	 * and the person on the right; on a phone it is the list or the person, with a way back.
	 */
	import { goto } from '$app/navigation';
	import { api } from '$lib/api/client';
	import BackLink from '$lib/ui/BackLink.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import InboxList from '$lib/sales/whatsapp/InboxList.svelte';
	import InboxPane from '$lib/sales/whatsapp/InboxPane.svelte';
	import { listQuery, nextAfter } from '$lib/sales/whatsapp/inbox';
	import type { InboxChannel, InboxFilter, InboxItem, InboxPage } from '$lib/sales/whatsapp/types';

	let { data } = $props();

	// The rows shown: the page the server loaded, and any older ones asked for with "Show more".
	let extra = $state<InboxItem[]>([]);
	let cursor = $state<string | null>(null);
	let loadingMore = $state(false);
	// The page last taken in. A plain variable: as `$state` it would hold a proxy of the page, never
	// equal to `data.page`, and the effect would run itself forever ("Something went wrong").
	let seen: unknown = null;
	$effect(() => {
		if (seen !== data.page) {
			seen = data.page;
			extra = [];
			cursor = data.page.next_cursor;
		}
	});

	const items = $derived([...data.page.items, ...extra]);
	const selected = $derived(items.find((i) => i.person_id === data.person) ?? null);

	function href(o: { filter?: InboxFilter; channel?: InboxChannel | null; person?: string | null }): string {
		const filter = o.filter ?? data.filter;
		const channel = o.channel === undefined ? data.channel : o.channel;
		const q = new URLSearchParams(listQuery(filter, channel).replace(/^\?/, ''));
		if (o.person) q.set('person', o.person);
		const s = q.toString();
		return s ? `?${s}` : '?';
	}

	async function more() {
		if (!cursor || loadingMore) return;
		loadingMore = true;
		try {
			const res = await api(fetch, `/api/sales/inbox${listQuery(data.filter, data.channel, cursor)}`);
			if (!res.ok) return;
			const page = (await res.json()) as InboxPage;
			const have = new Set(items.map((i) => i.person_id));
			extra = [...extra, ...page.items.filter((i) => !have.has(i.person_id))];
			cursor = page.next_cursor;
		} finally {
			loadingMore = false;
		}
	}

	// After Done the next row opens, or the list shows when nothing is left.
	function resolved(id: string) {
		const next = nextAfter(items, id);
		void goto(href({ person: next }), { replace: true, reset: false });
	}

	let alerts = $state(typeof Notification === 'undefined' ? 'unsupported' : Notification.permission);
	async function askAlerts() {
		alerts = await Notification.requestPermission();
	}
</script>

<svelte:head><title>Inbox · Sales</title></svelte:head>

<PageHeader title="Inbox">
	{#snippet side()}
		{#if alerts === 'default'}
			<button type="button" class="btn quiet" onclick={askAlerts}>Get alerts when this tab is in the background</button>
		{/if}
	{/snippet}
</PageHeader>

<div class="inbox" data-view={selected ? 'pane' : 'list'}>
	<div class="left">
		<InboxList {items} selected={selected?.person_id ?? null} filter={data.filter} channel={data.channel} canSeeAll={data.canSeeAll} hasMore={cursor !== null} {loadingMore} {href} onmore={more} />
	</div>
	<div class="right">
		{#if selected}
			<div class="back"><BackLink exact parent={{ label: 'the list', href: href({ person: null }) }} /></div>
			{#key selected.person_id}
				<InboxPane item={selected} onresolved={resolved} />
			{/key}
		{:else}
			<p class="muted hint">Choose a row to read it and reply.</p>
		{/if}
	</div>
</div>

<style>
	.inbox {
		display: grid;
		grid-template-columns: minmax(16rem, 24rem) minmax(0, 1fr);
		gap: var(--space-5);
		align-items: start;
	}
	.back {
		display: none;
	}
	.hint {
		margin: 0;
		padding: var(--space-4);
	}
	@media (max-width: 52rem) {
		.inbox {
			grid-template-columns: minmax(0, 1fr);
		}
		.inbox[data-view='pane'] .left,
		.inbox[data-view='list'] .right {
			display: none;
		}
		.back {
			display: block;
			margin-bottom: var(--space-2);
		}
	}
</style>
