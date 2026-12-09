<script lang="ts">
	/**
	 * The sales area (contract C6): its tabs. The pieces that live across pages — the phone dock
	 * (lane C), call-back reminders (lane B) and the wrap-up card (lane A) — are mounted in the
	 * signed-in layout, so leaving the sales area mid-call keeps the call (review P7).
	 */
	import { page } from '$app/state';
	import { salesLinks } from '$lib/sales/nav';
	import InboxBadge from '$lib/sales/whatsapp/InboxBadge.svelte';
	import { scrollRow } from '$lib/ui/scroll-row';

	let { data, children } = $props();

	const tabs = $derived(salesLinks(data.me, page.url.pathname));
</script>

<!-- On a phone the row scrolls sideways: the edge with more tabs fades, and the open tab is kept
     in view (QA I4). -->
<nav class="ui-tabs__list tabs" aria-label="Sales" use:scrollRow={page.url.pathname}>
	{#each tabs as t (t.href)}
		<a class="ui-tabs__tab" href={t.href} data-state={t.current ? 'active' : 'inactive'} aria-current={t.current ? 'page' : undefined}>{t.label}{#if t.href === '/sales/inbox'}<InboxBadge />{/if}</a>
	{/each}
</nav>

<div class="body">
	{@render children()}
</div>

<style>
	.tabs {
		margin-bottom: var(--space-6);
		scrollbar-width: none;
	}
	.tabs::-webkit-scrollbar {
		display: none;
	}
	.tabs a {
		display: inline-flex;
		align-items: center;
		text-decoration: none;
		white-space: nowrap;
		margin-bottom: -1px;
	}
	.tabs a:focus-visible {
		outline-offset: -2px;
	}
</style>
