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
	import Icon from '$lib/ui/Icon.svelte';
	import { CHEVRON_RIGHT } from '$lib/ui/icons';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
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
	let projectsBox = $state<HTMLElement>();
	/** The skip link lands on the "Projects" heading itself, past the things to do. */
	function toProjects(e: MouseEvent) {
		const heading = projectsBox?.querySelector<HTMLElement>('h2');
		if (!heading) return;
		e.preventDefault();
		heading.tabIndex = -1;
		heading.focus();
	}
	const waits = $derived(home.needs_you.filter((n) => !n.can_act));
	const released = (id: string) => home.projects.find((v) => v.project_id === id)?.files_ready_on;
</script>

<div class="page">
	{#if projects.length === 0}
		<PageHeader title="No projects" />
		<EmptyState line="You are not on a project right now. If you should be, ask the person at the studio who invited you." />
	{:else}
		{#if rows.length > 0}<a class="skip-link inner" href="#projects-box" onclick={toProjects}>Skip to your projects</a>{/if}
		<PageHeader title={thingsHeading(rows.length)} />
		{#if rows.length > 0}
			<section id="needs-you" aria-label="Things for you">
				<List label="Things for you" hideLabel count={rows.length}>
					{#each rows as t, i (t.key)}
						<!-- Rows of one project stand together; each still names its project (UX review 11.8), and an answer day the row above already gave is not said again. -->
						{@const prev = i > 0 ? rows[i - 1] : null}
						{@const together = !!prev && prev.project === t.project}
						<li class="need" class:together data-testid="need" data-key={t.key}>
							<div class="what">
								<span class="project">{t.project}</span>
								<strong>{t.title}</strong>
								{#if t.by}<span>{t.by}</span>{/if}
								{#if t.urgency}<DayBar urgency={t.urgency} today={home.today} size="mini" due={together && prev?.due === t.due ? '' : t.due} />{/if}
							</div>
							<a class="btn" class:quiet={i > 0} href={t.href} aria-label={t.name}>{t.button}</a>
						</li>
					{/each}
				</List>
			</section>
		{/if}
		{#if waits.length > 0}
			<section id="waiting-for-lead" aria-label="With your team">
				{#each waits as n (n.key)}<p data-key={n.key}>{n.project_name}: {waitingLine(n, home.today, null)}</p>{/each}
			</section>
		{/if}

		<div id="projects-box" bind:this={projectsBox}>
			<List label={rows.length > 0 ? 'All your projects' : 'Projects'} count={projects.length}>
				{#each projects as p (p.id)}
					{@const s = projectStatus(p, home.needs_you, !!released(p.id))}
					<ListRow name={p.name} href="/projects/{p.id}" detail={deliveryLine(p, released(p.id), home.today)} testid="project-card">
						{#snippet status()}<span class="go"><Status kind={s.kind} text={s.text} /><span class="arrow" aria-hidden="true"><Icon path={CHEVRON_RIGHT} size={18} /></span></span>{/snippet}
					</ListRow>
				{/each}
			</List>
		</div>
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
	.need {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-4);
		min-height: var(--row);
		padding: var(--space-3) var(--space-4);
		border-bottom: 1px solid var(--border);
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
		hyphens: manual;
		overflow-wrap: break-word;
	}
	.what span {
		color: var(--text);
		hyphens: manual;
		overflow-wrap: break-word;
	}
	/* The project's name: a small label above the first thing of that project. */
	.what .project {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	/* A project row opens: the arrow says so. */
	.go {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
	}
	.arrow {
		display: inline-flex;
		color: var(--text-2);
	}
	.need .btn {
		flex: none;
		min-width: 88px;
	}
	#waiting-for-lead p {
		margin: 0 0 var(--space-1);
	}
	@media (max-width: 767px) {
		/* The words take the width and the button goes under them, full width, as on the studio's
		   Home; every row has the same padding (UI audit 23 Dec, 48). */
		.need {
			flex-direction: column;
			align-items: stretch;
			gap: var(--space-3);
		}
		.need .btn {
			width: 100%;
		}
		/* Every row alike: the bar on its own line, the words under it, however many days it has. */
		.what :global(.daybar) {
			display: grid;
			justify-items: start;
		}
	}
</style>
