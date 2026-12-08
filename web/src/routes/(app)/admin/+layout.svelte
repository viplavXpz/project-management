<script lang="ts">
	import { page } from '$app/state';
	import { adminTabs, tabIsCurrent } from '$lib/admin/access';
	import { scrollHint } from '$lib/ui/scroll-hint';

	let { data, children } = $props();

	const tabs = $derived(adminTabs(data.access));
</script>

<nav class="ui-tabs__list tabs" aria-label="Admin" use:scrollHint>
	{#each tabs as t (t.href)}
		<a class="ui-tabs__tab" href={t.href} data-state={tabIsCurrent(t, page.url.pathname) ? 'active' : 'inactive'} aria-current={tabIsCurrent(t, page.url.pathname) ? 'page' : undefined}>{t.label}</a>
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
