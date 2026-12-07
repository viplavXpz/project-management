<script lang="ts">
	import { tick } from 'svelte';
	import { goto } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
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
			{#if !preview}
				<button type="button" class="btn quiet" aria-disabled={m.busy || !hasUnread} onclick={() => hasUnread && markAll()}>
					Mark all as read
				</button>
			{/if}
		{/snippet}
	</PageHeader>
	<FormMessage {message} />

	<div class="filter">
		<label for="category" class="sr-only">Show</label>
		<Select id="category" value={category} {options} onValueChange={choose} />
	</div>

	{#if data.page.items.length === 0}
		<EmptyState
			line={data.category
				? `Nothing here for ${CATEGORIES[data.category as keyof typeof CATEGORIES].label}.`
				: data.paged
					? 'There is nothing further back.'
					: 'Nothing yet. When something needs you, it shows up here.'}
		/>
	{:else}
		<NoticeList items={data.page.items} group boxed {now} />
	{/if}

	<nav class="paging" aria-label="Pages">
		{#if data.paged}
			<a class="btn quiet" href={data.category ? `/notifications?category=${data.category}` : '/notifications'}>Back to the newest</a>
		{/if}
		{#if nextHref}
			<a class="btn quiet" href={nextHref} rel="next">Older</a>
		{/if}
	</nav>

	<p class="settings-link"><a href="/settings/notifications">Notification settings</a></p>
</div>

<style>
	.page {
		max-width: var(--read);
		margin: 0 auto;
	}
	.filter {
		max-width: 20rem;
		margin-bottom: var(--space-4);
	}
	.paging {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		margin-top: var(--space-4);
	}
	.settings-link {
		margin: var(--space-6) 0 0;
	}
</style>
