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
	 * Which tabs exist follows the person's rights on this project. People is a page like the others.
	 * ```
	 */
	import { page } from '$app/state';
	import { projectTabs } from './tabs';
	import { projectCaps } from './versions';
	import { scrollHint } from '$lib/ui/scroll-hint';

	let { id, side, people }: {
		id: string;
		side: 'studio' | 'client';
		/** Whether the People page can open for this person (the project page knows); default: the studio sees it. */
		people?: boolean;
	} = $props();

	// What the person may open decides which tabs exist: versions for the studio's people who
	// may see them; People is there for everyone (read-only for a client who may not invite).
	const caps = $derived(projectCaps(page.data.me ?? null, id));
	const tabs = $derived(
		projectTabs(id, page.url.pathname, side, {
			versions: caps.has('version.view_internal') || caps.has('version.view_shared'),
			// Every client person reads who is on the project (UX review 11.8); inviting stays with client.invite.
			people: people ?? true
		})
	);
</script>

<nav class="ui-tabs__list project-tabs" aria-label="Project pages" use:scrollHint>
	{#each tabs as tab (tab.href)}
			<a
				class="ui-tabs__tab"
				href={tab.href}
				aria-current={tab.current ? 'page' : undefined}
				data-state={tab.current ? 'active' : 'inactive'}
				data-guide="tab-{tab.label.toLowerCase()}"
				data-testid="project-tab-{tab.label.toLowerCase()}">{tab.label}</a
			>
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
	/* Five tabs fit a 360 px phone (the last was cut to "Tea": UI audit 23 Dec, 43); with room to
	   spare they share it. */
	@media (max-width: 767px) {
		.project-tabs {
			gap: 0;
		}
		.project-tabs a.ui-tabs__tab {
			flex: 1 1 auto;
			justify-content: center;
			padding: 0 var(--space-1);
			font-size: 0.9rem;
		}
	}
</style>
