<script lang="ts">
	/**
	 * The Inbox's watcher (design §8.6), drawing nothing: the layout mounts it once for sales
	 * people (R16), whatever the page. It asks the server once, then again on a live hint about
	 * the Inbox (`sales_inbox`) and when the tab comes back into view; it never polls. When the
	 * count goes up: in front, a toast; in a background tab, a
	 * browser notification "Inbox · New reply" if the rep allowed them. No name or message is ever
	 * in any of these. While anything waits, the count stands in front of the page's own title,
	 * "(3) Meena Iyer · Sales" (review 5.2: the page keeps its name). `bind:count` reads the number.
	 */
	import { onMount } from 'svelte';
	import { afterNavigate } from '$app/navigation';
	import { api } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { inboxTitle, replyNotice } from './notify';

	let { count = $bindable(0) }: { count?: number } = $props();
	let previous = -1;

	function permission(): 'granted' | 'denied' | 'default' | 'unsupported' {
		return typeof Notification === 'undefined' ? 'unsupported' : Notification.permission;
	}

	function showTitle(n: number) {
		if (typeof document === 'undefined') return;
		const title = inboxTitle(n, document.title);
		if (title !== document.title) document.title = title;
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
		};
		document.addEventListener('visibilitychange', visible);
		const off = onLive(['sales_inbox'], () => void refresh());
		// A page that changes its own title later (a count of its own) gets the Inbox count back.
		const head = document.querySelector('head');
		const seen = new MutationObserver(() => showTitle(count));
		if (head) seen.observe(head, { subtree: true, childList: true, characterData: true });
		return () => {
			document.removeEventListener('visibilitychange', visible);
			off();
			seen.disconnect();
			showTitle(0);
		};
	});

	// A new page sets its own title: put the count back after it.
	afterNavigate(() => queueMicrotask(() => showTitle(count)));
</script>
