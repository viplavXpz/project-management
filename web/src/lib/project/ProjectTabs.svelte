<script lang="ts">
	/**
	 * ProjectTabs: the pages of one project as a row of links under its title (Overview, Versions,
	 * Files, History, People). Each tab is its own page, so these are links, drawn like `Tabs`; the
	 * current one has `aria-current="page"`. On a phone the row scrolls sideways.
	 *
	 * ```svelte
	 * <PageHeader … />
	 * <ProjectTabs id={data.id} side="studio" />
	 *
	 * Which tabs exist follows the person's rights on this project. The studio's People is a side
	 * panel: with `onpeople` its tab opens the panel on the page the person is on.
	 * ```
	 */
	import { page } from '$app/state';
	import { projectTabs } from './tabs';
	import { projectCaps } from './versions';
	import { scrollHint } from '$lib/ui/scroll-hint';

	let { id, side, people, peopleOpen = false, onpeople }: {
		id: string;
		side: 'studio' | 'client';
		/** Whether the People panel can open for this person (the project page knows); default: the studio sees it. */
		people?: boolean;
		/** The studio's People is a panel, not a page: it is open now. */
		peopleOpen?: boolean;
		/** Opens that panel on the page the person is on. */
		onpeople?: () => void;
	} = $props();

	// What the person may open decides which tabs exist: versions for the studio's people who
	// may see them, People for a client who may invite (the studio's People is always there).
	const caps = $derived(projectCaps(page.data.me ?? null, id));
	const tabs = $derived(
		projectTabs(id, page.url.pathname, side, {
			versions: caps.has('version.view_internal') || caps.has('version.view_shared'),
			people: people ?? (side === 'studio' || caps.has('client.invite'))
		})
	);
</script>

<nav class="ui-tabs__list project-tabs" aria-label="Project pages" use:scrollHint>
	{#each tabs as tab (tab.href)}
		{#if tab.label === 'People' && onpeople}
			<!-- The panel opens over this page: the address keeps the page and adds `?open=people`. -->
			<a
				class="ui-tabs__tab"
				href="{page.url.pathname}?open=people"
				aria-expanded={peopleOpen}
				data-state="inactive"
				data-guide="tab-people"
				data-testid="project-tab-people"
				onclick={(e) => {
					e.preventDefault();
					onpeople();
				}}>{tab.label}</a
			>
		{:else}
			<a
				class="ui-tabs__tab"
				href={tab.href}
				aria-current={tab.current ? 'page' : undefined}
				data-state={tab.current ? 'active' : 'inactive'}
				data-guide="tab-{tab.label.toLowerCase()}"
				data-testid="project-tab-{tab.label.toLowerCase()}">{tab.label}</a
			>
		{/if}
	{/each}
</nav>

<style>
	.project-tabs {
		margin: 0 0 var(--space-5);
	}
	.project-tabs a {
		display: inline-flex;
		align-items: center;
		text-decoration: none;
		white-space: nowrap;
	}
	/* Five tabs fit a 390 px phone (People was cut off at the edge). */
	@media (max-width: 767px) {
		.project-tabs {
			gap: 0;
		}
		.project-tabs a.ui-tabs__tab {
			padding: 0 var(--space-2);
			font-size: 0.9rem;
		}
	}
</style>
