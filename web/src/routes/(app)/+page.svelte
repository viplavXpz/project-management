<script lang="ts">
	import HealthBadge from '$lib/components/HealthBadge.svelte';
	import StageSteps from '$lib/components/StageSteps.svelte';
	import TurnBadge from '$lib/components/TurnBadge.svelte';
	import { STAGES, STAGE_LABEL, formatDay, istToday } from '$lib/format';
	import { roundsText, turnText } from '$lib/project/review-summary';

	const today = istToday();

	let { data } = $props();

	/** The URL for this view with one query change; keeps the other choice. */
	function href(change: { view?: string; filter?: string | null; archived?: boolean }) {
		const view = change.view ?? (data.side === 'studio' ? data.view : 'list');
		const filter = change.filter === undefined ? (data.side === 'studio' ? data.filter : null) : change.filter;
		const q = new URLSearchParams();
		if (view === 'board') q.set('view', 'board');
		if (filter) q.set('filter', filter);
		const archived = change.archived ?? (data.side === 'studio' ? data.archived : false);
		if (archived) q.set('archived', '1');
		const s = q.toString();
		return s ? `/?${s}` : '/';
	}

	const counterDefs = [
		{ key: 'waiting', label: 'waiting on client', field: 'waiting_on_client' },
		{ key: 'client_overdue', label: 'client feedback overdue', field: 'client_overdue' },
		{ key: 'at_risk', label: 'at risk', field: 'at_risk' },
		{ key: 'late', label: 'late', field: 'late' },
		{ key: 'due_week', label: 'due this week', field: 'due_this_week' }
	] as const;

	const activeLabel = $derived(
		data.side === 'studio' ? counterDefs.find((c) => c.key === data.filter)?.label : undefined
	);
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
					<StageSteps stage={project.stage} compact client />
					<p class="row">
						<HealthBadge health={project.health} />
						<span class="muted">
							{project.delivery_date ? `Delivery ${formatDay(project.delivery_date)}` : 'Delivery date to be agreed'}
						</span>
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
			{@const on = data.filter === c.key}
			<li>
				<a
					class="counter"
					class:active={on}
					href={href({ filter: on ? null : c.key })}
					aria-current={on ? 'true' : undefined}
					title={on ? 'Show all projects' : `Show only projects ${c.label}`}
				>
					{#if on}<span aria-hidden="true">✓</span>{/if}
					<strong>{data.counters[c.field]}</strong>
					{c.label}
				</a>
			</li>
		{/each}
	</ul>

	<p class="archived-switch">
		<a href={href({ archived: !data.archived })}>
			{data.archived ? 'Hide archived projects' : 'Show archived projects too'}
		</a>
	</p>

	{#if activeLabel}
		<p class="showing" role="status">
			Showing projects {activeLabel}{data.archived ? ' (archived projects are never counted)' : ''}.
			<a href={href({ filter: null })}>Show all projects</a>
		</p>
	{/if}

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
						<p class="muted">
							{project.code} · {project.client_company_name}{project.archived ? ' · Archived' : ''}
						</p>
						<StageSteps stage={project.stage} />
					</div>
					<dl class="facts">
						<div>
							<dt class="sr-only">Whose turn</dt>
							<dd data-testid="turn-cell">
								<TurnBadge turn={project.turn} />
								{#if project.turn === 'client' && (project.turn_due_on || project.client_overdue_days)}
									<span class:overdue={(project.client_overdue_days ?? 0) > 0}>
										{#if (project.client_overdue_days ?? 0) > 0}<span aria-hidden="true">⚠ </span>{/if}{turnText(project, today).replace(/^Client · /, '')}
									</span>
								{/if}
							</dd>
						</div>
						<div>
							<dt class="sr-only">Rounds</dt>
							<dd class="muted" data-testid="rounds-cell">Rounds {roundsText(project)}</dd>
						</div>
						<div>
							<dt class="sr-only">Delivery</dt>
							<dd>{project.delivery_date ? formatDay(project.delivery_date) : 'No date yet'}</dd>
						</div>
						<div>
							<dt class="sr-only">Health</dt>
							<dd>{#if project.archived}<span class="archived">Archived</span>{:else}<HealthBadge health={project.health} />{/if}</dd>
						</div>
					</dl>
				</li>
			{/each}
		</ul>
	{:else}
		<div class="board">
			{#each STAGES as stage (stage)}
				{@const items = data.projects.filter((p) => p.stage === stage)}
				<section aria-label={STAGE_LABEL[stage]}>
					<h2>{STAGE_LABEL[stage]} <span class="count">{items.length}</span></h2>
					{#if items.length === 0}
						<p class="muted empty">Nothing here</p>
					{:else}
						<ul>
							{#each items as project (project.id)}
								<li class="card board-card">
									<a class="title" href={`/projects/${project.id}`}><span class="clamp">{project.name}</span></a>
									<p class="muted">{project.code}</p>
									{#if project.archived}<span class="archived">Archived</span>{:else}<HealthBadge health={project.health} />{/if}
								</li>
							{/each}
						</ul>
					{/if}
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
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		padding: 0 var(--space-4);
		color: var(--text);
		text-decoration: none;
	}
	.switch a[aria-current='page'] {
		background: var(--surface-3);
		color: var(--text-strong);
		font-weight: 600;
	}
	.overdue {
		color: var(--warn, #9a5b00);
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
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 44px;
		padding: 0 var(--space-4);
		border: 1px solid var(--border);
		border-radius: 999px;
		color: var(--text);
		text-decoration: none;
	}
	.counter.active {
		background: var(--accent);
		border-color: var(--accent);
		color: var(--on-accent);
		font-weight: 600;
	}
	.showing {
		margin: 0 0 var(--space-4);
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
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		gap: var(--space-4);
		align-items: center;
		padding: var(--space-4) var(--space-5);
	}
	.facts {
		display: grid;
		grid-template-columns: auto auto auto auto;
		align-items: center;
		gap: var(--space-4);
		margin: 0;
		justify-content: end;
		white-space: nowrap;
	}
	.facts dd {
		margin: 0;
	}
	@media (max-width: 820px) {
		.row-card {
			grid-template-columns: minmax(0, 1fr);
		}
		.facts {
			grid-template-columns: repeat(2, auto);
			justify-content: start;
		}
	}
	h2 {
		font-size: 1.05rem;
		margin-bottom: var(--space-1);
	}
	h2 a,
	.board .title {
		color: var(--text-strong);
		text-decoration: none;
		display: inline-block;
		min-height: 24px;
	}
	/* Keep very long names from swallowing the list. */
	h2 a,
	.board .clamp {
		display: -webkit-box;
		-webkit-line-clamp: 3;
		line-clamp: 3;
		-webkit-box-orient: vertical;
		overflow: hidden;
	}
	p {
		margin: 0 0 var(--space-2);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		align-items: center;
	}
	/* Four equal columns on wide screens, two by two on tablets, one under another on phones. */
	.board {
		display: grid;
		gap: var(--space-4);
		grid-template-columns: repeat(4, minmax(0, 1fr));
		align-items: start;
	}
	@media (max-width: 1023px) {
		.board {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
	}
	@media (max-width: 600px) {
		.board {
			grid-template-columns: minmax(0, 1fr);
		}
	}
	.board section h2 {
		color: var(--text-2);
		font-size: 0.9rem;
		text-transform: uppercase;
		letter-spacing: 0.06em;
	}
	.count {
		display: inline-block;
		min-width: 1.6em;
		padding: 0 var(--space-2);
		border-radius: 999px;
		background: var(--surface-3);
		color: var(--text);
		text-align: center;
		letter-spacing: 0;
	}
	.archived-switch {
		margin: 0 0 var(--space-3);
	}
	.archived-switch a {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
	}
	/* The whole board card opens the project, not only its title. */
	.board-card {
		position: relative;
	}
	.board-card .title::after {
		content: '';
		position: absolute;
		inset: 0;
		border-radius: var(--radius-card);
	}
	.archived {
		font-size: 0.85rem;
		padding: 2px var(--space-3);
		border: 1px dashed var(--text-2);
		border-radius: 999px;
		color: var(--text-2);
	}
	.empty {
		border: 1px dashed var(--border);
		border-radius: var(--radius-card);
		padding: var(--space-4);
		text-align: center;
	}
</style>
