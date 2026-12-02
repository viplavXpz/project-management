<script lang="ts">
	import { tick } from 'svelte';
	import { goto } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, provideMutator } from '$lib/ui/mutate.svelte';
	import NoticeList from '$lib/notify/NoticeList.svelte';
	import { CATEGORIES, categoriesFor } from '$lib/notify/labels';

	let { data } = $props();
	const m = provideMutator();
	let message = $state('');
	let heading = $state<HTMLElement>();

	const side = $derived(data.me.side === 'client' ? 'client' : 'studio');
	const preview = $derived(!!data.me.preview_of);
	const hasUnread = $derived(data.page.items.some((n) => !n.read));
	const now = $derived(new Date());

	// Choosing an option does nothing by itself (arrow keys would reload the list at every step);
	// the Apply button submits. Without scripts the form is a plain GET.
	function apply(e: SubmitEvent) {
		e.preventDefault();
		const category = new FormData(e.currentTarget as HTMLFormElement).get('category');
		const q = category ? `?category=${encodeURIComponent(String(category))}` : '';
		void goto(`/notifications${q}`);
	}

	async function markAll() {
		message = '';
		const result = await m.run(() => sendJson(fetch, 'POST', '/api/me/notices/read', { all: true }), {
			done: 'All marked as read'
		});
		message = messageOf(result);
		// The pressed button is disabled now: move focus to the page heading.
		await tick();
		heading?.focus();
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
	<div class="top">
		<h1 tabindex="-1" bind:this={heading}>Notifications</h1>
		<div class="tools">
			<form class="filter" method="get" action="/notifications" onsubmit={apply}>
				<label>
					<span class="sr-only">Show</span>
					<select class="field" name="category" value={data.category}>
						<option value="">All notifications</option>
						{#each categoriesFor(side) as key (key)}
							<option value={key}>{CATEGORIES[key].label}</option>
						{/each}
					</select>
				</label>
				<button type="submit" class="btn secondary">Apply</button>
			</form>
			{#if !preview}
				<button
					type="button"
					class="btn secondary"
					aria-disabled={m.busy || !hasUnread}
					onclick={() => hasUnread && markAll()}
				>
					Mark all as read
				</button>
			{/if}
		</div>
	</div>
	<FormMessage {message} />

	{#if data.page.items.length === 0}
		<p class="muted empty">
			{#if data.category}
				Nothing here for {CATEGORIES[data.category as keyof typeof CATEGORIES].label}.
			{:else if data.paged}
				There is nothing further back.
			{:else}
				Nothing yet. When something needs you, it shows up here.
			{/if}
		</p>
	{:else}
		<div class="card list">
			<NoticeList items={data.page.items} group {now} />
		</div>
	{/if}

	<nav class="paging" aria-label="Pages">
		{#if data.paged}
			<a class="btn secondary" href={data.category ? `/notifications?category=${data.category}` : '/notifications'}>
				Back to the newest
			</a>
		{/if}
		{#if nextHref}
			<a class="btn secondary" href={nextHref} rel="next">Older</a>
		{/if}
	</nav>

	<p class="muted settings-link">
		Choose what reaches you by email and WhatsApp in <a href="/settings/notifications">Notification settings</a>.
	</p>
</div>

<style>
	.page {
		max-width: 48rem;
	}
	.top {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin-bottom: var(--space-4);
	}
	h1 {
		margin: 0;
	}
	.tools {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		align-items: center;
	}
	.filter {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.filter .field {
		min-width: 14rem;
	}
	h1:focus {
		outline: none;
	}
	.list {
		padding: var(--space-2);
	}
	.empty {
		padding: var(--space-5) 0;
	}
	.paging {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		margin-top: var(--space-4);
	}
	.settings-link {
		margin-top: var(--space-5);
	}
</style>
