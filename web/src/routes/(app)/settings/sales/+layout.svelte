<script lang="ts">
	/**
	 * Sales settings (Part 4): one section per page, the menu on the left (a row of tabs on a
	 * phone). Each section saves with its own Save at the foot, or in place where it is a list.
	 */
	import { page } from '$app/state';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';
	import { settingsSections } from '$lib/sales/settings/sections';
	import { scrollHint } from '$lib/ui/scroll-hint';

	let { data, children } = $props();
	provideMutator();

	const sections = $derived(settingsSections(data.me));
</script>

<svelte:head><title>Sales settings · Sales</title></svelte:head>

<PageHeader title="Sales settings" />
<div class="settings">
	<nav class="menu" aria-label="Settings sections" use:scrollHint data-testid="settings-menu">
		{#each sections as s (s.slug)}
			{@const current = page.url.pathname === `/sales/settings/${s.slug}`}
			<a href="/sales/settings/{s.slug}" class:current aria-current={current ? 'page' : undefined}>{s.label}</a>
		{/each}
	</nav>
	<div class="section">{@render children()}</div>
</div>

<style>
	.settings {
		display: grid;
		grid-template-columns: 13rem minmax(0, 1fr);
		gap: var(--space-8, 2.5rem);
		align-items: start;
	}
	.menu {
		display: grid;
		gap: var(--space-1);
		position: sticky;
		top: var(--space-4);
	}
	.menu a {
		display: block;
		padding: var(--space-2) var(--space-3);
		border-radius: var(--radius-card);
		color: var(--text-2);
		text-decoration: none;
		white-space: nowrap;
	}
	.menu a:hover {
		background: var(--surface-2, var(--surface-1));
		color: var(--text-strong);
	}
	.menu a.current {
		background: var(--surface-2, var(--surface-1));
		color: var(--text-strong);
		font: var(--t-strong);
	}
	.section {
		min-width: 0;
		max-width: 48rem;
	}
	@media (max-width: 767px) {
		.settings {
			grid-template-columns: minmax(0, 1fr);
			gap: var(--space-4);
		}
		.menu {
			position: static;
			display: flex;
			overflow-x: auto;
			scrollbar-width: none;
			border-bottom: 1px solid var(--border);
		}
		.menu::-webkit-scrollbar {
			display: none;
		}
		.menu a {
			border-radius: 0;
			border-bottom: 2px solid transparent;
		}
		.menu a.current {
			border-bottom-color: var(--text-strong);
			background: transparent;
		}
	}
</style>
