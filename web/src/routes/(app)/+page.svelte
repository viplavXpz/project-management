<script lang="ts">
	import HealthBadge from '$lib/components/HealthBadge.svelte';
	import StageSteps from '$lib/components/StageSteps.svelte';
	import TurnBadge from '$lib/components/TurnBadge.svelte';
	import { STAGES, STAGE_LABEL, formatDay } from '$lib/format';

	let { data } = $props();

	/** The URL for this view with one query change; keeps the other choice. */
	function href(change: { view?: string; filter?: string | null }) {
		const view = change.view ?? (data.side === 'studio' ? data.view : 'list');
		const filter = change.filter === undefined ? (data.side === 'studio' ? data.filter : null) : change.filter;
		const q = new URLSearchParams();
		if (view === 'board') q.set('view', 'board');
		if (filter) q.set('filter', filter);
		const s = q.toString();
		return s ? `/?${s}` : '/';
	}

	const counterDefs = [
		{ key: 'waiting', label: 'waiting on client', field: 'waiting_on_client' },
		{ key: 'at_risk', label: 'at risk', field: 'at_risk' },
		{ key: 'late', label: 'late', field: 'late' },
		{ key: 'due_week', label: 'due this week', field: 'due_this_week' }
	] as const;
</script>

<svelte:head>
	<title>Projects · Xperienz</title>
</svelte:head>

{#if data.side === 'client'}
	<h1>Your projects</h1>
	{#if data.clientProjects.length === 0}
		<p class="muted">You don't have any projects yet.</p>
	{:else}
		<ul class="cards">
			{#each data.clientProjects as project (project.id)}
				<li class="card">
					<h2><a href={`/projects/${project.id}`}>{project.name}</a></h2>
					<StageSteps stage={project.stage} />
					<p class="row">
						<HealthBadge health={project.health} />
						{#if project.delivery_date}
							<span class="muted">Delivery {formatDay(project.delivery_date)}</span>
						{/if}
					</p>
				</li>
			{/each}
		</ul>
	{/if}
{:else}
	<div class="head">
		<h1>Projects</h1>
		<div class="actions">
			<nav class="switch" aria-label="View">
				<a href={href({ view: 'list' })} aria-current={data.view === 'list' ? 'page' : undefined}>List</a>
				<a href={href({ view: 'board' })} aria-current={data.view === 'board' ? 'page' : undefined}>Board</a>
			</nav>
			{#if data.canCreate}
				<a class="btn" href="/projects/new">New project</a>
			{/if}
		</div>
	</div>

	<ul class="counters" aria-label="Filters">
		{#each counterDefs as c (c.key)}
			<li>
				<a
					class="counter"
					class:active={data.filter === c.key}
					href={href({ filter: data.filter === c.key ? null : c.key })}
					aria-current={data.filter === c.key ? 'true' : undefined}
				>
					<strong>{data.counters[c.field]}</strong> {c.label}
				</a>
			</li>
		{/each}
	</ul>

	{#if data.total === 0}
		<p class="muted">No projects yet. Create the first one.</p>
	{:else if data.projects.length === 0}
		<p class="muted">Nothing matches this filter.</p>
	{:else if data.view === 'list'}
		<ul class="rows">
			{#each data.projects as project (project.id)}
				<li class="card row-card">
					<div class="main">
						<h2><a href={`/projects/${project.id}`}>{project.name}</a></h2>
						<p class="muted">{project.code} · {project.client_company_name}</p>
						<StageSteps stage={project.stage} />
					</div>
					<div class="facts">
						<TurnBadge turn={project.turn} />
						<span class="muted">Rounds {project.rounds_used} of {project.round_limit}</span>
						<span>{project.delivery_date ? formatDay(project.delivery_date) : 'No date yet'}</span>
						<HealthBadge health={project.health} />
					</div>
				</li>
			{/each}
		</ul>
	{:else}
		<div class="board">
			{#each STAGES as stage (stage)}
				<section aria-label={STAGE_LABEL[stage]}>
					<h2>{STAGE_LABEL[stage]}</h2>
					<ul>
						{#each data.projects.filter((p) => p.stage === stage) as project (project.id)}
							<li class="card">
								<a href={`/projects/${project.id}`}>{project.name}</a>
								<p class="muted">{project.code}</p>
								<HealthBadge health={project.health} />
							</li>
						{/each}
					</ul>
				</section>
			{/each}
		</div>
	{/if}
{/if}

<style>
	.head {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		align-items: center;
		gap: var(--space-3);
	}
	.actions {
		display: flex;
		gap: var(--space-4);
		align-items: center;
	}
	.switch {
		display: inline-flex;
		border: 1px solid var(--border);
		border-radius: 999px;
		overflow: hidden;
	}
	.switch a {
		padding: var(--space-2) var(--space-4);
		color: var(--text);
		text-decoration: none;
	}
	.switch a[aria-current='page'] {
		background: var(--surface-3);
		color: var(--text-strong);
		font-weight: 600;
	}
	.counters {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		list-style: none;
		padding: 0;
		margin: var(--space-4) 0;
	}
	.counter {
		display: inline-block;
		padding: var(--space-2) var(--space-4);
		border: 1px solid var(--border);
		border-radius: 999px;
		color: var(--text);
		text-decoration: none;
	}
	.counter.active {
		border-color: var(--accent);
		color: var(--text-strong);
	}
	.rows,
	.cards,
	.board ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	.cards {
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 18rem), 1fr));
	}
	.row-card {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-4);
		padding: var(--space-4) var(--space-5);
	}
	.facts {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-4);
	}
	h2 {
		font-size: 1.05rem;
		margin-bottom: var(--space-1);
	}
	h2 a,
	.board a {
		color: var(--text-strong);
		text-decoration: none;
	}
	p {
		margin: 0 0 var(--space-2);
	}
	.row {
		display: flex;
		gap: var(--space-3);
		align-items: center;
	}
	.board {
		display: grid;
		gap: var(--space-4);
		grid-template-columns: repeat(auto-fit, minmax(14rem, 1fr));
		align-items: start;
	}
	.board section h2 {
		color: var(--text-2);
		font-size: 0.9rem;
		text-transform: uppercase;
		letter-spacing: 0.06em;
	}
</style>
