<script lang="ts">
	/**
	 * The Inbox's watcher (design §8.6), drawing nothing: the layout mounts it once for sales
	 * people (R16), whatever the page. It asks the server once, then again on a live hint about
	 * the Inbox (`sales_inbox`) and when the tab comes back into view; it never polls. When the
	 * count goes up: in front, a toast and "Inbox (3)" in the page title; in a background tab, a
	 * browser notification "Inbox · New reply" if the rep allowed them. No name or message is ever
	 * in any of these. `bind:count` reads the number (the old tab row's badge).
	 */
	import { onMount } from 'svelte';
	import { afterNavigate } from '$app/navigation';
	import { api } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { inboxTitle, replyNotice } from './notify';

	let { count = $bindable(0) }: { count?: number } = $props();
	let previous = -1;
	let baseTitle = '';

	function permission(): 'granted' | 'denied' | 'default' | 'unsupported' {
		return typeof Notification === 'undefined' ? 'unsupported' : Notification.permission;
	}

	function showTitle(n: number) {
		if (typeof document === 'undefined') return;
		const title = inboxTitle(n);
		if (title && document.visibilityState === 'visible') {
			if (!document.title.startsWith('Inbox (')) baseTitle = document.title;
			document.title = title;
		} else if (baseTitle && document.title.startsWith('Inbox (')) {
			document.title = baseTitle;
			baseTitle = '';
		}
	}

	function announce(n: number) {
		if (previous >= 0) {
			const notice = replyNotice({ previous, count: n, visible: document.visibilityState === 'visible', permission: permission() });
			if (notice?.via === 'toast') toast(notice.text);
			else if (notice?.via === 'browser') new Notification(notice.title, { body: notice.body, tag: 'sales-inbox' });
		}
		previous = n;
		count = n;
		showTitle(n);
	}

	async function refresh() {
		try {
			const res = await api(fetch, '/api/sales/inbox/count');
			if (res.ok) announce(((await res.json()) as { count: number }).count);
		} catch {
			// Offline: the count stays as it was.
		}
	}

	onMount(() => {
		void refresh();
		const visible = () => {
			if (document.visibilityState === 'visible') void refresh();
			else showTitle(0);
		};
		document.addEventListener('visibilitychange', visible);
		const off = onLive(['sales_inbox'], () => void refresh());
		return () => {
			document.removeEventListener('visibilitychange', visible);
			off();
		};
	});

	// A new page sets its own title: put the count back after it.
	afterNavigate(() => queueMicrotask(() => showTitle(count)));
</script>
