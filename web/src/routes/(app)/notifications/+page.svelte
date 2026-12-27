<script lang="ts">
	import { tick } from 'svelte';
	import { goto } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Tabs from '$lib/ui/Tabs.svelte';
	import { ownPlace } from '$lib/shell/items';
	import Select from '$lib/ui/Select.svelte';
	import { messageOf, provideMutator } from '$lib/ui/mutate.svelte';
	import NoticeList from '$lib/notify/NoticeList.svelte';
	import { CATEGORIES, categoriesFor } from '$lib/notify/labels';

	let { data } = $props();
	const m = provideMutator();
	let message = $state('');

	const side = $derived(data.me.side === 'client' ? 'client' : 'studio');
	const preview = $derived(!!data.me.preview_of);
	const hasUnread = $derived(data.page.items.some((n) => !n.read));
	const now = $derived(new Date());
	// All / Unread: two tabs over the page's own list (the server filters by topic, not by read).
	let show = $state('all');
	const unread = $derived(data.page.items.filter((n) => !n.read));
	const shown = $derived(show === 'unread' ? unread : data.page.items);
	// Today, then Earlier (the person's own day).
	const startOfToday = $derived(new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime());
	const today = $derived(shown.filter((n) => new Date(n.created_at).getTime() >= startOfToday));
	const earlier = $derived(shown.filter((n) => new Date(n.created_at).getTime() < startOfToday));
	// Where "what needs me now" is: the person's own first page (Home, My work or Today).
	const home = $derived(data.me.side === 'client' ? { label: 'Home', href: '/' } : ownPlace(data.me));

	// Choosing a category shows it at once (the list is a link: no button to press).
	let category = $derived(data.category);
	const options = $derived([
		{ value: '', label: 'All notifications' },
		...categoriesFor(side).map((key) => ({ value: key, label: CATEGORIES[key].label }))
	]);
	function choose(value: string) {
		if (value === data.category) return;
		void goto(value ? `/notifications?category=${encodeURIComponent(value)}` : '/notifications');
	}

	async function markAll() {
		message = '';
		const result = await m.run(() => sendJson(fetch, 'POST', '/api/me/notices/read', { all: true }), {
			done: 'All marked as read'
		});
		message = messageOf(result);
		// The pressed button is disabled now: move focus to the page heading.
		await tick();
		document.querySelector<HTMLElement>('main h1')?.focus();
	}

	const nextHref = $derived(
		data.page.next
			? `/notifications?${new URLSearchParams({
					...(data.category ? { category: data.category } : {}),
					before: data.page.next
				})}`
			: ''
	);
</script>

<svelte:head><title>Notifications · Xperienz</title></svelte:head>

<div class="page">
	<PageHeader title="Notifications">
		{#snippet side()}
			<a class="btn quiet" href="/settings/notifications" data-testid="notification-settings-link">Notification settings</a>
			{#if !preview && hasUnread}
				<button type="button" class="btn quiet" aria-disabled={m.busy} onclick={() => markAll()}>
					Mark all as read
				</button>
			{/if}
		{/snippet}
	</PageHeader>
	<FormMessage {message} />

	<p class="pointer" data-testid="needs-you-pointer">Things that need you right now are on <a class="tap" href={home.href}>{home.label}</a>.</p>

	<!-- Nothing to sort yet: no tabs and no topic list over an empty page. -->
	{#if data.page.items.length > 0 || data.category || data.paged}
	<div class="bar">
		<Tabs
			bind:value={show}
			label="Show notifications"
			tabs={[
				{ value: 'all', label: 'All' },
				{ value: 'unread', label: unread.length > 0 ? `Unread (${unread.length})` : 'Unread' }
			]}
		>
			{#snippet panel()}{/snippet}
		</Tabs>
		<div class="filter">
			<label for="category" class="sr-only">Topic</label>
			<Select id="category" value={category} {options} onValueChange={choose} />
		</div>
	</div>
	{/if}

	{#if data.page.items.length === 0}
		<EmptyState
			line={data.category
				? `Nothing here for ${CATEGORIES[data.category as keyof typeof CATEGORIES].label}.`
				: data.paged
					? 'There is nothing further back.'
					: side === 'client'
						? 'Nothing yet. When something needs you, it shows up here, and we email you too.'
						: 'Nothing yet. When something needs you, it shows up here.'}
		/>
	{:else if shown.length === 0}
		<EmptyState line="You have read everything on this page." />
	{:else}
		{#if today.length > 0}
			<h2 class="day">Today</h2>
			<NoticeList items={today} group boxed {now} />
		{/if}
		{#if earlier.length > 0}
			<h2 class="day">Earlier</h2>
			<NoticeList items={earlier} group boxed {now} />
		{/if}
	{/if}

	<nav class="paging" aria-label="Pages">
		{#if data.paged}
			<a class="btn quiet" href={data.category ? `/notifications?category=${data.category}` : '/notifications'}>Back to the newest</a>
		{/if}
		{#if nextHref}
			<a class="btn quiet" href={nextHref} rel="next">Older</a>
		{/if}
	</nav>

</div>

<style>
	/* The same left edge as the other pages (the page is "wide"); its list keeps a reading width.
	   The header spans the page, so "Notification settings" stands on the page's right edge, not
	   mid-page at the end of the list's width (UI audit 23 Dec, 35). */
	.page > :global(:not(.ph)) {
		max-width: var(--read);
	}
	/* A client's pages are one centred 720 px column under the top bar (review 3.1, CL-11). */
	:global([data-shell='top']) .page {
		max-width: 720px;
		margin: 0 auto;
	}
	.pointer {
		margin: 0 0 var(--space-3);
		color: var(--text-2);
	}
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin-bottom: var(--space-4);
	}
	.filter {
		width: 12rem;
	}
	.day {
		margin: var(--space-4) 0 var(--space-2);
		font: var(--t-label);
		color: var(--text-2);
	}
	.paging {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		margin-top: var(--space-4);
	}
</style>
