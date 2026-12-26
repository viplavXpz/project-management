<!--
	The bell (Plan 7 D20): the unread count ("99+" above 99; the accessible name is
	"Notifications, 3 unread"), and a panel with the latest 10 and "See all notifications". It
	polls nothing: a live hint about notices (`onLive(['notices'])`) refetches, and so does coming
	back to the tab (the fallback when the stream is down).

	Three forms: the bell (the top bar, the phone's top strip), the row (`row`: the sidebar's
	foot, its panel opening to the right of the sidebar; `folded`: the icon, a dot for unread, the
	name as tooltip) and the icon button (`icon`: one of the two icon buttons on the sidebar's
	account row, ruling 8; its panel also opens to the right of the sidebar, its name is its
	tooltip). On a phone the panel is a sheet.
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { BELL } from '$lib/ui/icons';
	import Popover from '$lib/ui/Popover.svelte';
	import { BESIDE_SIDEBAR } from '$lib/shell/beside';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import NoticeList from './NoticeList.svelte';
	import { bellLabel } from './labels';
	import type { NoticePage, NoticeItem } from './types';

	let {
		readOnly = false,
		zone,
		row = false,
		icon = false,
		folded = false
	}: { readOnly?: boolean; zone?: string; row?: boolean; icon?: boolean; folded?: boolean } = $props();
	const beside = $derived(row || icon);

	// A phone: the panel is a sheet (a dialog from the bottom), not a panel hanging off the bell.
	let narrow = $state(false);
	onMount(() => {
		const mq = window.matchMedia('(max-width: 767px)');
		const set = () => (narrow = mq.matches);
		set();
		mq.addEventListener('change', set);
		return () => mq.removeEventListener('change', set);
	});

	let unread = $state(0);
	let items = $state<NoticeItem[]>([]);
	let loaded = $state(false);
	let failed = $state(false);
	let open = $state(false);
	let now = $state(new Date());
	let heading = $state<HTMLElement>();
	let allLink = $state<HTMLElement>();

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
			(heading ?? allLink)?.focus();
		} catch {
			toast('We could not mark them as read. Try again.', 'error');
		}
	}
</script>

{#snippet button(props: Record<string, unknown>)}
	{#if row}
		<button type="button" {...props} class="ui-navrow" class:folded aria-label={bellLabel(unread)} data-testid="notice-bell">
			<span class="ui-navrow__icon"><Icon path={BELL} size={19} /></span>
			<span class="ui-navrow__label">Notifications</span>
			{#if unread > 0}
				{#if folded}
					<span class="ui-navrow__dot" aria-hidden="true" data-testid="notice-count"></span>
				{:else}
					<span class="ui-navrow__chip" aria-hidden="true" data-testid="notice-count">{unread > 99 ? '99+' : unread}</span>
				{/if}
			{/if}
		</button>
	{:else}
		<button type="button" class="bell" class:small={icon} {...props} aria-label={bellLabel(unread)} data-testid="notice-bell">
			<Icon path={BELL} size={22} />
			{#if unread > 0}
				<span class="dot" aria-hidden="true" data-testid="notice-count"></span>
			{/if}
		</button>
	{/if}
{/snippet}

{#snippet body(sheet: boolean)}
	<div class="panel" class:sheet>
		<div class="head">
			{#if !sheet}<h2 tabindex="-1" bind:this={heading}>Notifications</h2>{/if}
			{#if !readOnly && unread > 0}
				<button type="button" class="btn quiet small" onclick={markAll}>Mark all as read</button>
			{/if}
		</div>
		{#if failed}
			<p class="muted pad" role="status">We could not load your notifications. Try again in a moment.</p>
		{:else if !loaded}
			<p class="muted pad" role="status">Loading…</p>
		{:else if items.length === 0}
			<EmptyState line="Nothing yet. When something needs you, it shows up here." />
		{:else}
			<NoticeList {items} compact {now} {zone} onopen={() => (open = false)} />
		{/if}
		<a class="all" href="/notifications" bind:this={allLink} onclick={() => (open = false)}>See all notifications</a>
		{#if sheet}<button type="button" class="btn quiet close" onclick={() => (open = false)}>Close</button>{/if}
	</div>
{/snippet}

{#if narrow}
	{@render button({ 'aria-haspopup': 'dialog', 'aria-expanded': open, onclick: () => (open = !open) })}
	<Dialog bind:open title="Notifications" class="notice-sheet">
		{@render body(true)}
	</Dialog>
{:else}
	<Popover bind:open label="Notifications" side={beside ? 'right' : 'bottom'} sideOffset={beside ? BESIDE_SIDEBAR : undefined} align="end" class="flush bell-panel">
		{#snippet trigger({ props })}
			{#if beside}
				<Tooltip text={bellLabel(unread)} side={icon ? 'top' : 'right'} delay={200} disabled={row && !folded} triggerProps={props}>
					{#snippet children({ props: merged })}{@render button(merged)}{/snippet}
				</Tooltip>
			{:else}
				{@render button(props)}
			{/if}
		{/snippet}
		{@render body(false)}
	</Popover>
{/if}

<style>
	.bell {
		position: relative;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: var(--hit-icon);
		height: var(--hit-icon);
		flex: none;
		padding: 0;
		background: transparent;
		color: var(--text-2);
		border: 0;
		border-radius: var(--radius-input);
		cursor: pointer;
	}
	.bell:hover {
		color: var(--text-strong);
	}
	/* On the sidebar's account row: 36 px, with the row's own hover. */
	.bell.small {
		width: 36px;
		height: 36px;
	}
	.bell.small:hover {
		background: var(--surface-2);
	}
	.bell.small .dot {
		top: 6px;
		right: 6px;
	}
	@media (pointer: coarse) {
		.bell.small {
			width: var(--hit);
			height: var(--hit);
		}
	}
	/* Unread: a white dot, like the mark on the initials; the number is in the bell's name. */
	.dot {
		position: absolute;
		top: 9px;
		right: 9px;
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: var(--text-strong);
	}
	/* Contrast themes drop background colours: the unread dot would vanish (round 7, 6.9). */
	@media (forced-colors: active) {
		.dot {
			forced-color-adjust: none;
			background: CanvasText;
		}
	}
	.panel {
		width: min(24rem, calc(100vw - 2 * var(--space-4)));
		max-height: min(32rem, 70vh);
		overflow-y: auto;
	}
	/* In the phone's sheet: the sheet's own width and scroll. */
	.panel.sheet {
		width: auto;
		max-height: none;
		overflow: visible;
	}
	.close {
		width: 100%;
		margin-top: var(--space-2);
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
		font: var(--t-head);
		color: var(--text-strong);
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
		min-height: var(--hit);
		margin-top: var(--space-2);
		border-top: 1px solid var(--border);
	}
</style>
