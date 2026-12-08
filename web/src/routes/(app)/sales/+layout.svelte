<script lang="ts">
	/**
	 * The sales area (contract C6): its tabs, and the pieces that live across its pages — the
	 * phone dock (lane C), call-back reminders (lane B) and the wrap-up card (lane A). Frozen
	 * after Wave 0.
	 */
	import { page } from '$app/state';
	import { salesLinks } from '$lib/sales/nav';
	import PhoneDock from '$lib/sales/calls/PhoneDock.svelte';
	import Reminders from '$lib/sales/day/Reminders.svelte';
	import WrapUpHost from '$lib/sales/people/WrapUpHost.svelte';
	import InboxBadge from '$lib/sales/whatsapp/InboxBadge.svelte';

	let { data, children } = $props();

	const tabs = $derived(salesLinks(data.me, page.url.pathname));
</script>

<nav class="ui-tabs__list tabs" aria-label="Sales">
	{#each tabs as t (t.href)}
		<a class="ui-tabs__tab" href={t.href} data-state={t.current ? 'active' : 'inactive'} aria-current={t.current ? 'page' : undefined}>{t.label}{#if t.href === '/sales/inbox'}<InboxBadge />{/if}</a>
	{/each}
</nav>

<div class="body">
	{@render children()}
</div>

<PhoneDock />
<Reminders />
<WrapUpHost />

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
