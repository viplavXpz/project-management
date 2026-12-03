<script lang="ts">
	/**
	 * The client's home, for people on two or more projects (one project opens directly): what is
	 * theirs to do across projects, then the projects. The first thing has the orange button.
	 */
	import { onMount } from 'svelte';
	import { invalidate } from '$app/navigation';
	import { page } from '$app/state';
	import type { ClientHome } from '$lib/home/types';
	import type { ClientProject } from '$lib/project/types';
	import DayBar from '$lib/ui/DayBar.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { releaseSeen } from './finals-seen';
	import { deliveryLine, projectStatus, things, thingsHeading, waitingLine } from './words';

	let { home, projects }: { home: ClientHome; projects: ClientProject[] } = $props();

	const userId = $derived<string>(page.data.me?.user_id ?? '');
	let hydrated = $state(false);
	onMount(() => {
		hydrated = true;
		// Coming back to the window reloads the home (Plan 6 D18), beside the live updates.
		const refresh = () => {
			if (document.visibilityState === 'visible') invalidate('app:client-home');
		};
		document.addEventListener('visibilitychange', refresh);
		return () => document.removeEventListener('visibilitychange', refresh);
	});

	const rows = $derived(
		things(home, projects).filter((t) => !t.files || !hydrated || !releaseSeen(userId, t.key.split(':')[1], t.files))
	);
	const waits = $derived(home.needs_you.filter((n) => !n.can_act));
	const released = (id: string) => home.projects.find((v) => v.project_id === id)?.files_ready_on;
</script>

<div class="page">
	{#if projects.length === 0}
		<PageHeader title="No projects" />
		<EmptyState line="You are not on a project right now. If you should be, ask the person at the studio who invited you." />
	{:else}
		{#if rows.length > 0}<a class="skip-link inner" href="#projects-h">Skip to your projects</a>{/if}
		<PageHeader title={thingsHeading(rows.length)} />
		<section id="needs-you" aria-label="Things for you">
			<!-- svelte-ignore a11y_no_redundant_roles -->
			<ul role="list">
				{#each rows as t, i (t.key)}
					<li data-testid="need" data-key={t.key}>
						<div class="what">
							<strong>{t.title}</strong>
							<span>{t.detail}</span>
							{#if t.urgency}<DayBar urgency={t.urgency} today={home.today} size="mini" due={t.due} />{/if}
						</div>
						<a class="btn" class:quiet={i > 0} href={t.href} aria-label={t.name}>{t.button}</a>
					</li>
				{/each}
			</ul>
		</section>
		{#if waits.length > 0}
			<section id="waiting-for-lead" aria-label="With your team">
				{#each waits as n (n.key)}<p data-key={n.key}>{n.project_name}: {waitingLine(n, home.today, null)}</p>{/each}
			</section>
		{/if}

		<section aria-labelledby="projects-h">
			<h2 id="projects-h" tabindex="-1">Projects</h2>
			<!-- svelte-ignore a11y_no_redundant_roles -->
			<ul role="list" class="projects">
				{#each projects as p (p.id)}
					{@const s = projectStatus(p, home.needs_you, !!released(p.id))}
					<li data-testid="project-card">
						<a class="name" href="/projects/{p.id}">{p.name}</a>
						<span class="state"><Status kind={s.kind} text={s.text} /></span>
						<span class="when num">{deliveryLine(p, released(p.id), home.today)}</span>
					</li>
				{/each}
			</ul>
		</section>
	{/if}
</div>

<style>
	.page {
		max-width: 720px;
		margin: 0 auto;
	}
	/* Hidden until a keyboard user lands on it: it jumps past the things to do (QA-6). */
	.inner:focus {
		top: calc(var(--top) + var(--space-2));
	}
	section {
		margin: 0 0 var(--space-6);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	#needs-you li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-4);
		min-height: var(--row);
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	#needs-you li:first-child {
		border-top: 1px solid var(--border);
	}
	.what {
		display: grid;
		min-width: 0;
	}
	.what :global(.daybar) {
		margin-top: var(--space-1);
	}
	strong {
		font: var(--t-strong);
		color: var(--text-strong);
		hyphens: auto;
	}
	.what span {
		color: var(--text);
		hyphens: auto;
	}
	.btn {
		flex: none;
		min-width: 88px;
	}
	#waiting-for-lead p {
		margin: 0 0 var(--space-1);
	}
	h2 {
		margin: 0;
		padding-bottom: var(--space-2);
		border-bottom: 1px solid var(--border);
		font: var(--t-label);
		color: var(--text-2);
	}
	.projects li {
		position: relative;
		display: grid;
		grid-template-columns: minmax(0, 1.6fr) minmax(0, 1fr) minmax(0, 1fr);
		grid-template-areas: 'name when state';
		align-items: center;
		gap: 0 var(--space-4);
		min-height: var(--row);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.projects li:hover {
		background: var(--surface-1);
	}
	.name {
		grid-area: name;
		font: var(--t-strong);
		color: var(--text-strong);
		text-decoration: none;
		hyphens: auto;
	}
	/* The whole row is the link. */
	.name::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.name:focus-visible {
		outline: none;
	}
	.name:focus-visible::after {
		outline: 2px solid var(--focus);
		outline-offset: -2px;
	}
	.state {
		grid-area: state;
	}
	.when {
		grid-area: when;
		color: var(--text);
	}
	/* A long name never runs into the state: two lines of its own, then when and state below. */
	@media (max-width: 767px) {
		/* Every row alike: the bar on its own line, the words under it, however many days it has. */
		.what :global(.daybar) {
			display: grid;
			justify-items: start;
		}
		.projects li {
			grid-template-columns: minmax(0, 1fr) auto;
			grid-template-areas: 'name name' 'when state';
			gap: var(--space-1) var(--space-3);
			padding: var(--space-3) 0;
		}
		.name {
			display: -webkit-box;
			-webkit-box-orient: vertical;
			-webkit-line-clamp: 2;
			line-clamp: 2;
			overflow: hidden;
		}
	}
</style>
