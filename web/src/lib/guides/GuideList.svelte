<script lang="ts">
	/**
	 * GuideList: the walk-throughs this person's rights allow, grouped by job, each with "Show me" (AI helper design
	 * 5.4). A walk-through about a project needs one: the one chosen here (the Help page opened from
	 * a project starts on that project). "Show me" takes the person to the walk-through's first page,
	 * then starts it.
	 */
	import { goto } from '$app/navigation';
	import { onMount, tick } from 'svelte';
	import { loadTwinStarts, twinName } from '$lib/studio/twins';
	import Select from '$lib/ui/Select.svelte';
	import { guides, pathFor } from './run.svelte';
	import { offered, onProject, type GuideWho } from './visible';

	let { me, projects, chosen = null }: {
		me: GuideWho | null | undefined;
		projects: { id: string; name: string }[];
		/** The project the Help page was opened from, if any. */
		chosen?: string | null;
	} = $props();

	const list = $derived(offered(guides.list(), me, projects.length));
	// Two projects with one name are told apart by the day each was started (round 3, ui 11).
	let starts = $state<Record<string, string>>({});
	onMount(() => {
		if (projects.length > 1) void loadTwinStarts().then((s) => (starts = s));
	});
	const nameOf = (p: { id: string; name: string }) => twinName(p.name, starts[p.id]);
	let picked = $state<string | null>(null);
	const project = $derived(projects.find((p) => p.id === (picked ?? chosen))?.id ?? projects[0]?.id ?? null);
	const needsProject = (id: string) => onProject(guides.list().find((g) => g.id === id) ?? { steps: [] });
	const shown = $derived(list.some((g) => needsProject(g.id)) && projects.length > 1);

	// By the job they are for (Help review 8, no. 3): plan, review, files and people.
	const GROUP: Record<string, string> = {
		'send-plan': 'Plan the project',
		'assign-artists': 'Plan the project',
		'move-dates': 'Plan the project',
		'record-decision': 'Plan the project',
		'add-files': 'Review with the client',
		'share-version': 'Review with the client',
		'upload-fix': 'Review with the client',
		'mark-fix-done': 'Review with the client',
		'invite-client': 'Files and people',
		'final-files': 'Files and people'
	};
	const ORDER = ['Plan the project', 'Review with the client', 'Files and people', 'More'];
	const sections = $derived(
		ORDER.map((name) => ({ name, guides: list.filter((g) => (GROUP[g.id] ?? 'More') === name) })).filter((s) => s.guides.length > 0)
	);
	const projectName = $derived.by(() => {
		const p = projects.find((x) => x.id === project);
		return p ? nameOf(p) : '';
	});

	async function show(id: string) {
		const first = guides.list().find((g) => g.id === id)?.steps[0];
		if (!first) return;
		const path = pathFor(first.page, { id: project ?? undefined });
		if (!path) return;
		await goto(path);
		await tick();
		guides.start(id);
	}
</script>

{#if shown}
	<div class="which">
		<label for="guide-project">Practice on project:</label>
		<div class="pick">
			<Select id="guide-project" value={project ?? ''} options={projects.map((p) => ({ value: p.id, label: nameOf(p) }))} onValueChange={(v) => (picked = v)} />
		</div>
	</div>
{/if}

{#each sections as sec (sec.name)}
	<h3 class="group">{sec.name}</h3>
	<ul role="list" class="guides" data-testid="guide-list">
		{#each sec.guides as g (g.id)}
			{@const blocked = needsProject(g.id) && !project}
			<li data-guide-id={g.id}>
				<span class="title">{g.title}{#if needsProject(g.id) && projectName}<span class="on">on {projectName}</span>{/if}</span>
				<button type="button" class="btn quiet show" disabled={blocked} aria-label="Show me: {g.title}" onclick={() => void show(g.id)}>Show me</button>
			</li>
		{/each}
	</ul>
{/each}

<style>
	.group {
		margin: var(--space-4) 0 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.guides {
		margin: var(--space-2) 0 0;
		padding: 0;
		list-style: none;
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
		border-bottom: 1px solid var(--border);
	}
	li:last-child {
		border-bottom: 0;
	}
	.title {
		color: var(--text-strong);
	}
	.on {
		margin-left: var(--space-2);
		color: var(--text-2);
		font: var(--t-label);
		font-weight: 400;
	}
	/* One line, always: the button never wraps ("Show me" on a phone). */
	.show {
		flex: none;
		white-space: nowrap;
	}
	.which {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		margin-top: var(--space-3);
	}
	.pick {
		flex: 0 1 20rem;
		min-width: 0;
	}
</style>
