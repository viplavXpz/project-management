<script lang="ts">
	/**
	 * The Inbox (design §8.6): one place for replies, oldest waiting first. The list is on the left
	 * and the person on the right; on a phone it is the list or the person, with a way back.
	 */
	import { goto, invalidate } from '$app/navigation';
	import { api, sendJson } from '$lib/api/client';
	import { page } from '$app/state';
	import { toast } from '$lib/ui/toast.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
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
	// On a wide window the oldest waiting message is open at once, so the reply side is in use; on
	// a phone it is the list first, then the person.
	let wide = $state(false);
	$effect(() => {
		const q = matchMedia('(min-width: 52.01rem)');
		wide = q.matches;
		const on = (e: MediaQueryListEvent) => (wide = e.matches);
		q.addEventListener('change', on);
		return () => q.removeEventListener('change', on);
	});
	const selected = $derived(items.find((i) => i.person_id === data.person) ?? (wide ? (items[0] ?? null) : null));
	const meId = $derived<string>(page.data.me?.user_id ?? '');

	// "Take it" on a row: the person becomes the rep's own, without opening the row first.
	async function claim(personId: string) {
		try {
			const res = await sendJson(fetch, 'POST', `/api/sales/inbox/${personId}/claim`);
			if (res.status === 409) toast('Someone else has just claimed this lead.', 'warning');
			else if (!res.ok) throw new Error('claim');
			else toast('This lead is yours now.');
			await invalidate('app:sales_inbox');
		} catch {
			toast('We could not take that one. Try again.', 'error');
		}
	}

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

	// The Inbox fits the window (small laptops, 29 Dec): where it starts in the page, for its height.
	let box = $state<HTMLDivElement>();
	$effect(() => {
		const el = box;
		if (!el) return;
		const place = () => el.style.setProperty('--inbox-top', `${Math.ceil(el.getBoundingClientRect().top + window.scrollY)}px`);
		place();
		const watch = new ResizeObserver(place);
		watch.observe(document.body);
		window.addEventListener('resize', place);
		return () => {
			watch.disconnect();
			window.removeEventListener('resize', place);
		};
	});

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

<div class="inbox" bind:this={box} class:none={items.length === 0} data-view={selected ? 'pane' : 'list'}>
	<div class="left">
		<InboxList {items} selected={selected?.person_id ?? null} filter={data.filter} channel={data.channel} canSeeAll={data.canSeeAll} {meId} onclaim={claim} hasMore={cursor !== null} {loadingMore} {href} onmore={more} keepPlace={wide} />
	</div>
	<!-- Nothing waiting: the list says so once, and there is no empty pane beside it (UI audit 23 Dec). -->
	{#if items.length > 0}
	<div class="right">
		{#if selected}
			<div class="back"><BackLink exact parent={{ label: 'the list', href: href({ person: null }) }} /></div>
			{#key selected.person_id}
				<InboxPane item={selected} onresolved={resolved} />
			{/key}
		{:else}
			<EmptyState line="Choose a message on the left to read it and reply." testid="inbox-pick" />
		{/if}
	</div>
	{/if}
</div>

<style>
	.inbox {
		display: grid;
		grid-template-columns: minmax(16rem, 24rem) minmax(0, 1fr);
		gap: var(--space-5);
		align-items: start;
	}
	.inbox.none {
		grid-template-columns: minmax(0, 32rem);
	}
	.back {
		display: none;
	}
	/* Side by side, the list and the conversation scroll separately and the page does not. */
	@media (min-width: 52.01rem) {
		.inbox:not(.none) {
			height: max(22rem, calc(100dvh - var(--inbox-top, 9rem) - var(--space-3) - var(--call-space) - var(--needs-email-space, 0px) - var(--wrapup-space, 0px)));
			grid-template-rows: minmax(0, 1fr);
			align-items: stretch;
		}
		.left,
		.right {
			display: flex;
			flex-direction: column;
			min-height: 0;
			min-width: 0;
		}
		/* The page's own room at the foot is what would make it scroll. */
		:global(main.content:has(.inbox:not(.none))) {
			padding-bottom: calc(var(--space-3) + var(--call-space) + var(--needs-email-space, 0px) + var(--wrapup-space, 0px));
		}
	}
	@media (min-width: 768px) and (max-height: 800px) {
		:global(main.content:has(.inbox) .ph) {
			margin-bottom: var(--space-3);
		}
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
