<script lang="ts">
	/**
	 * One project on the home (Plan 6 D15): name, health (text and shape), the progress line, the
	 * delivery and rounds line, and a text tag when something waits on it.
	 */
	import HealthBadge from '$lib/components/HealthBadge.svelte';
	import StageSteps from '$lib/components/StageSteps.svelte';
	import type { ClientProject } from '$lib/project/types';
	import ProgressLine from './ProgressLine.svelte';
	import { NOT_DETAILED, cardLine } from './home';
	import type { HomeProjectView } from './types';

	let {
		project,
		view,
		tag
	}: { project: ClientProject; view?: HomeProjectView; tag: 'needs' | 'waiting' | 'waiting_studio' | null } = $props();
</script>

<li class="card" data-testid="project-card">
	<div class="head">
		<h3><a href={`/projects/${project.id}`}>{project.name}</a></h3>
		<HealthBadge health={project.late ? 'late' : 'on_track'} />
	</div>
	{#if view?.detailed && view.steps.length === 0}
		<p class="muted" data-testid="still-planning">The studio is still planning this project.</p>
	{:else if view?.detailed}
		<ProgressLine steps={view.steps} />
	{:else}
		<StageSteps stage={project.stage} compact client />
		<p class="muted">{NOT_DETAILED}</p>
	{/if}
	<p class="muted">{cardLine(project)}</p>
	{#if tag === 'needs'}
		<p class="tag"><span aria-hidden="true">●</span> Needs you</p>
	{:else if tag === 'waiting'}
		<p class="tag quiet">Waiting for your client lead</p>
	{:else if tag === 'waiting_studio'}
		<p class="tag quiet">Waiting for the studio to hear from your team</p>
	{/if}
</li>

<style>
	.card {
		display: grid;
		gap: var(--space-1);
		list-style: none;
		padding: var(--space-4);
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		align-items: center;
		gap: var(--space-2);
	}
	h3 {
		margin: 0;
		font-size: 1.05rem;
		min-width: 0;
		overflow-wrap: anywhere;
	}
	h3 a {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		color: var(--text-strong);
		text-decoration: none;
	}
	p {
		margin: 0;
	}
	.tag {
		margin-top: var(--space-1);
		font-weight: 600;
		color: var(--text-strong);
	}
	.tag.quiet {
		color: var(--text-2);
		font-weight: 400;
	}
</style>
