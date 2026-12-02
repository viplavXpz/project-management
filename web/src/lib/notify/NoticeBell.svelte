<!--
	The bell in the header (Plan 7 D20): the unread count ("99+" above 99; the accessible name is
	"Notifications, 3 unread"), and a panel with the latest 10. It polls nothing: a live hint
	about notices (`onLive(['notices'])`) refetches, and so does coming back to the tab (the
	fallback when the stream is down).
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import Popover from '$lib/ui/Popover.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import NoticeList from './NoticeList.svelte';
	import { bellCount, bellLabel } from './labels';
	import type { NoticePage, NoticeItem } from './types';

	let { readOnly = false, zone }: { readOnly?: boolean; zone?: string } = $props();

	let unread = $state(0);
	let items = $state<NoticeItem[]>([]);
	let loaded = $state(false);
	let failed = $state(false);
	let open = $state(false);
	let now = $state(new Date());
	let heading = $state<HTMLElement>();

	async function refreshCount() {
		try {
			const res = await api(fetch, '/api/me/notices/unread');
			if (res.ok) unread = ((await res.json()) as { count: number }).count;
		} catch {
			// Offline: the count stays as it was.
		}
	}

	async function refreshList() {
		try {
			const res = await api(fetch, '/api/me/notices?limit=10');
			if (!res.ok) throw new Error('list');
			items = ((await res.json()) as NoticePage).items;
			failed = false;
			now = new Date();
		} catch {
			failed = true;
		} finally {
			loaded = true;
		}
	}

	function refresh() {
		void refreshCount();
		if (open) void refreshList();
	}

	onMount(() => {
		void refreshCount();
		const visible = () => {
			if (document.visibilityState === 'visible') refresh();
		};
		window.addEventListener('focus', visible);
		document.addEventListener('visibilitychange', visible);
		const off = onLive(['notices'], refresh);
		return () => {
			window.removeEventListener('focus', visible);
			document.removeEventListener('visibilitychange', visible);
			off();
		};
	});

	$effect(() => {
		if (open) void refreshList();
	});

	async function markAll() {
		try {
			const res = await sendJson(fetch, 'POST', '/api/me/notices/read', { all: true });
			if (!res.ok) throw new Error('read');
			unread = 0;
			items = items.map((n) => ({ ...n, read: true }));
			// The button that was pressed is gone now: keep the keyboard in the panel.
			await tick();
			heading?.focus();
		} catch {
			toast('We could not mark them as read. Try again.', 'error');
		}
	}
</script>

<Popover bind:open label="Notifications" side="bottom" align="end" class="flush bell-panel">
	{#snippet trigger({ props })}
		<button type="button" class="bell" {...props} aria-label={bellLabel(unread)} data-testid="notice-bell">
			<svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">
				<path d="M6 9a6 6 0 0 1 12 0c0 5 2 6 2 7H4c0-1 2-2 2-7z" />
				<path d="M10 20a2 2 0 0 0 4 0" />
			</svg>
			{#if unread > 0}
				<span class="badge" aria-hidden="true" data-testid="notice-count">{bellCount(unread)}</span>
			{/if}
		</button>
	{/snippet}

	<div class="panel">
		<div class="head">
			<h2 tabindex="-1" bind:this={heading}>Notifications</h2>
			{#if !readOnly && unread > 0}
				<button type="button" class="link-button" onclick={markAll}>Mark all as read</button>
			{/if}
		</div>
		{#if failed}
			<p class="muted pad" role="status">We could not load your notifications. Try again in a moment.</p>
		{:else if !loaded}
			<p class="muted pad" role="status">Loading…</p>
		{:else if items.length === 0}
			<p class="muted pad">Nothing yet. When something needs you, it shows up here.</p>
		{:else}
			<NoticeList {items} compact {now} {zone} onopen={() => (open = false)} />
		{/if}
		<a class="all" href="/notifications" onclick={() => (open = false)}>See all notifications</a>
	</div>
</Popover>

<style>
	.bell {
		position: relative;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 44px;
		height: 44px;
		flex: none;
		padding: 0;
		background: transparent;
		color: var(--text-2);
		border: 1px solid transparent;
		border-radius: 50%;
		cursor: pointer;
	}
	.bell:hover {
		color: var(--text-strong);
		background: var(--surface-3);
	}
	.badge {
		position: absolute;
		top: 2px;
		right: 0;
		min-width: 20px;
		height: 20px;
		padding: 0 5px;
		border-radius: 10px;
		background: var(--text-strong);
		color: var(--bg);
		font-size: 12px;
		font-weight: 700;
		line-height: 20px;
		text-align: center;
	}
	.panel {
		width: min(24rem, calc(100vw - 2 * var(--space-4)));
		max-height: min(32rem, 70vh);
		overflow-y: auto;
	}
	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		padding: 0 var(--space-2);
		margin-right: 44px;
	}
	h2 {
		font-size: 15px;
		margin: 0;
	}
	.pad {
		padding: var(--space-3) var(--space-2);
		margin: 0;
	}
	.all {
		display: flex;
		align-items: center;
		justify-content: center;
		min-height: 44px;
		margin-top: var(--space-2);
		border-top: 1px solid var(--border);
	}
</style>
