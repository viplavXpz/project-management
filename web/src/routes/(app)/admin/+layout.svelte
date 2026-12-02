<script lang="ts">
	import { page } from '$app/state';
	import { adminTabs, tabIsCurrent } from '$lib/admin/access';

	let { data, children } = $props();

	const tabs = $derived(adminTabs(data.access));
</script>

<nav class="tabs" aria-label="Admin">
	{#each tabs as t (t.href)}
		<a href={t.href} aria-current={tabIsCurrent(t, page.url.pathname) ? 'page' : undefined}>{t.label}</a>
	{/each}
</nav>

<div class="body">
	{@render children()}
</div>

<style>
	.tabs {
		display: flex;
		gap: var(--space-5);
		margin-bottom: var(--space-6);
		border-bottom: 1px solid var(--border);
		overflow-x: auto;
		scrollbar-width: none;
	}
	.tabs::-webkit-scrollbar {
		display: none;
	}
	.tabs a {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
		color: var(--text-2);
		text-decoration: none;
		white-space: nowrap;
		margin-bottom: -1px;
		box-shadow: inset 0 -2px transparent;
	}
	.tabs a:hover {
		color: var(--text-strong);
	}
	.tabs a[aria-current='page'] {
		color: var(--text-strong);
		box-shadow: inset 0 -2px var(--text-strong);
	}
	.tabs a:focus-visible {
		outline-offset: -2px;
	}
	@media (max-width: 767px) {
		.tabs {
			gap: var(--space-4);
		}
	}
</style>
