<script lang="ts">
	/**
	 * The client home (Plan 6 D15, mockup A): "Hi {name}", what needs the person, what waits on
	 * their client lead, a card per project with its progress line, and the newest decisions
	 * across projects. One project and nothing waiting is just that project's card.
	 */
	import { onMount } from 'svelte';
	import { invalidate } from '$app/navigation';
	import History from '$lib/project/History.svelte';
	import type { ClientProject, HistoryEntryClient } from '$lib/project/types';
	import NeedsList from './NeedsList.svelte';
	import ProjectCard from './ProjectCard.svelte';
	import { homeLayout, projectTag, viewOf } from './home';
	import type { ClientHome } from './types';

	let { home, projects }: { home: ClientHome; projects: ClientProject[] } = $props();

	const layout = $derived(homeLayout(home.projects, home.needs_you));
	const entries = $derived(home.recent.map((r) => r.entry as HistoryEntryClient));
	/** Each recent entry's project: the prefix, and the link to its place in that history. */
	const where = $derived(
		Object.fromEntries(
			home.recent.map((r) => [
				r.entry.id,
				{ name: r.project_name, href: `/projects/${r.project_id}/history#entry-${r.entry.id}` }
			])
		)
	);

	onMount(() => {
		// Plan 6 D18: until live updates (Plan 7), coming back to the window reloads the home.
		const refresh = () => {
			if (document.visibilityState === 'visible') invalidate('app:client-home');
		};
		document.addEventListener('visibilitychange', refresh);
		return () => document.removeEventListener('visibilitychange', refresh);
	});
</script>

<h1>Hi {home.first_name}</h1>

{#if projects.length === 0}
	<p class="muted">You don't have any projects yet.</p>
{:else if layout === 'single'}
	<ul class="cards">
		{#each projects as project (project.id)}
			<ProjectCard {project} view={viewOf(home, project.id)} tag={null} />
		{/each}
	</ul>
{:else}
	{#if home.needs_you.length > 0}
		<a class="skip sr-only" href="#projects-h">Skip to your projects</a>
	{/if}
	<NeedsList items={home.needs_you} today={home.today} />

	<section aria-labelledby="projects-h">
		<h2 id="projects-h" tabindex="-1">Your projects</h2>
		{#if home.truncated}
			<p class="muted">The most recently active projects show their progress. Open the others to see where they stand.</p>
		{/if}
		<ul class="cards">
			{#each projects as project (project.id)}
				<ProjectCard {project} view={viewOf(home, project.id)} tag={projectTag(project.id, home.needs_you)} />
			{/each}
		</ul>
	</section>

	{#if entries.length > 0}
		<section aria-labelledby="recent-h">
			<h2 id="recent-h">Recent decisions</h2>
			<History {entries} audience="client" projects={where} />
		</section>
	{/if}
{/if}

<style>
	/* Hidden until a keyboard user lands on it: it jumps past "Needs you" (QA-6). */
	.skip:focus {
		position: static;
		display: inline-block;
		width: auto;
		height: auto;
		clip: auto;
		overflow: visible;
		margin-top: var(--space-3);
		min-height: 44px;
		line-height: 44px;
	}
	section {
		margin-top: var(--space-5);
	}
	.cards {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 18rem), 1fr));
	}
</style>
