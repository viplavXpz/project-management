<!--
	The studio home: what needs you, what waits on clients, what runs. One row per thing, with the
	button that does it; projects in trouble say why. Finding a project is Find's (the sidebar's
	Find, Ctrl K): the redesign took Home's own box away (spec Part 2, the Projects row).
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { invalidate } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import { rowDay } from '$lib/format';
	import { goingText, stillGoing, UNDO_MESSAGES } from '$lib/review/share-rules';
	import { shareClock } from '$lib/review/share-clock.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import type { StudioHomeData } from '$lib/server/studio-home';
	import { counts } from '$lib/shell/counts.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { messageOf, provideMutator } from '$lib/ui/mutate.svelte';
	import Things from './Things.svelte';
	import { healthText, type Running } from './things';
	import { loadTwinStarts, twinName } from './twins';

	let { data }: { data: StudioHomeData } = $props();

	const mutator = provideMutator();

	// ---- UX 6.1: my shares still in their hold, each with its Undo, at the top
	const clock = shareClock();
	const holds = $derived((data.home.sharing ?? []).filter((s) => stillGoing(s.due_at, clock.now)));
	let holdMessage = $state('');
	// A hold that has run out: read the page again until it has gone (it then leaves this list).
	$effect(() => {
		if (!(data.home.sharing ?? []).some((s) => !stillGoing(s.due_at, clock.now))) return;
		const t = setInterval(() => void invalidate('app:home').catch(() => {}), 4000);
		return () => clearInterval(t);
	});
	async function undoShare(s: { project_id: string; version_id: string }) {
		if (mutator.busy) return;
		holdMessage = '';
		const result = await mutator.run(
			() => sendJson(fetch, 'DELETE', `/api/projects/${encodeURIComponent(s.project_id)}/versions/${encodeURIComponent(s.version_id)}/share`),
			{ messages: UNDO_MESSAGES, done: 'Not shared. The client saw nothing.' }
		);
		holdMessage = messageOf(result, { confirmed: true });
	}

	const RUNNING_FOLD = 5;
	// Two projects with one name: Running says when each was started, as "Needs you" does (round 3, ui 11).
	let starts = $state<Record<string, string>>({});
	onMount(() => void loadTwinStarts().then((s) => (starts = s)));
	const home = $derived(data.home);
	const needs = $derived(home.needs_you);
	const waiting = $derived(home.waiting);
	const running = $derived(home.running);
	/** A project already listed above (with its reason and its button) is not told its reason again in Running. */
	const listedAbove = $derived(new Set([...needs, ...waiting].map((t) => t.project_id).filter(Boolean)));

	/** My work's own count (the menu's number beside it): tasks given to this person, which this page does not list. */
	const mine = $derived(counts.value.my_work ?? 0);
	const title = $derived(
		home.needs_you.length === 0
			? mine > 0
				? 'Nothing needs you on your projects'
				: 'Nothing needs you'
			: home.needs_you.length === 1
				? '1 thing needs you'
				: `${home.needs_you.length} things need you`
	);
	// A phone shows the first rows and a button for the rest (nine rows were a thousand pixels).
	let phone = $state(false);
	const NEEDS_PHONE = 4;
	const WAITING_PHONE = 3;
	const next = (r: Running) =>
		r.next ? `${r.next.milestone_name}, ${rowDay(r.next.due_on, home.today)}` : r.delivery_date ? `Delivery ${rowDay(r.delivery_date, home.today)}` : 'No date yet';

	// Links of older summaries and emails (`/?filter=waiting`) land on their group.
	onMount(() => {
		const query = matchMedia('(max-width: 767px)');
		phone = query.matches;
		const change = () => (phone = query.matches);
		query.addEventListener('change', change);
		return () => query.removeEventListener('change', change);
	});
	onMount(() => {
		const filter = new URL(location.href).searchParams.get('filter');
		if (!filter) return;
		const id = filter === 'waiting' || filter === 'client_overdue' ? 'waiting' : 'running';
		document.getElementById(id)?.scrollIntoView({ block: 'start' });
	});
</script>

<PageHeader {title}>
	{#snippet meta()}
		{data.seesAll ? 'All studio projects.' : 'Projects you are on.'}
		{#if mine > 0}<a class="mine" href="/my-work" data-testid="my-work-link">{mine === 1 ? 'You have 1 task in My work' : `You have ${mine} tasks in My work`}</a>{/if}
	{/snippet}
	{#snippet side()}
		{#if data.canCreate}<a class="btn" href="/projects/new">New project</a>{/if}
	{/snippet}
</PageHeader>

{#if holds.length > 0}
	<List label="Going to the client" count={holds.length} testid="share-holds">
		{#each holds as s (s.version_id)}
			<ListRow
				name="{s.milestone_name}, Draft {s.number}"
				href="/projects/{s.project_id}/versions/{s.version_id}"
				detail={s.project_name}
				date={goingText(s.due_at, clock.now, 'the client', false)}
				dateWidth="16rem"
				action={data.previewing ? null : { label: 'Undo', onclick: () => void undoShare(s), busy: mutator.busy }}
				testid="share-hold"
			/>
		{/each}
	</List>
	<FormMessage message={holdMessage} />
{/if}

{#if needs.length > 0}
	<List label="Needs you" testid="needs-you">
		<Things label="Needs you" inList headings rows={needs} limit={phone ? NEEDS_PHONE : undefined} today={home.today} waiting={home.waiting} readOnly={data.previewing} />
	</List>
{/if}

{#if waiting.length > 0}
	<div id="waiting">
		<List label="Waiting on clients" count={waiting.length} note="oldest first" testid="waiting">
			<Things label="Waiting on clients" inList rows={waiting} limit={phone ? WAITING_PHONE : undefined} today={home.today} waiting={home.waiting} readOnly={data.previewing} />
		</List>
	</div>
{/if}

<div id="running">
	<List label="Running" count={running.length} testid="running">
		{#snippet empty()}
			<EmptyState line="No projects yet." action={data.canCreate ? { label: 'New project', href: '/projects/new' } : undefined} />
		{/snippet}
		{#each running.slice(0, RUNNING_FOLD) as r (r.project_id)}
			{@const flagged = r.stage !== 'delivered' && r.health !== 'on_track'}
			<!-- The label says how it stands in a word; the reason reads after the client's name. -->
			<ListRow
				name={twinName(r.name, starts[r.project_id], home.today)}
				href="/projects/{r.project_id}"
				detail={flagged && !listedAbove.has(r.project_id) ? [r.client_company_name, healthText(r.health, r.health_reason, home.today).replace(/^(Late|At risk)(: )?/, '')].filter(Boolean).join(' · ') : r.client_company_name}
				date={next(r)}
				testid="running-row"
			>
				{#snippet status()}
					<span data-testid="health">
						{#if r.stage === 'delivered'}
							<Status kind="done" text="Delivered" />
						{:else if r.on_hold}
							<Status kind="on_hold" text="On hold" />
						{:else if flagged}
							<Status kind={r.health === 'late' ? 'late' : 'at_risk'} text={r.health === 'late' ? 'Late' : 'At risk'} />
						{/if}
					</span>
				{/snippet}
			</ListRow>
		{/each}
		{#if running.length > RUNNING_FOLD}
			<li class="fold"><a class="btn text" href="/projects">Show all {running.length} on Projects</a></li>
		{/if}
	</List>
</div>

{#if data.showArchived}
	<List label="Archived" count={data.archived.length} testid="archived">
		{#snippet empty()}<EmptyState line="Nothing is archived." />{/snippet}
		{#each data.archived as p (p.id)}
			<ListRow name={p.name} href="/projects/{p.id}" detail={p.client_company_name} date={p.delivery_date ? rowDay(p.delivery_date, home.today) : ''} testid="archived-row" />
		{/each}
	</List>
{/if}
<p class="switch">
	<a class="plain" href={data.showArchived ? '/' : '/?archived=1'} data-sveltekit-reset="false">{data.showArchived ? 'Hide archived projects' : 'Show archived projects'}</a>
</p>

<style>
	.fold {
		display: flex;
		align-items: center;
		min-height: var(--hit);
		padding: 0 var(--space-4);
		border-top: 1px solid var(--border);
	}
	.fold .btn {
		padding: 0;
	}
	/* "Layout review, Thu 14 Mar" is a sentence, not a bare date: it gets the room for one line. */
	@media (min-width: 768px) {
		#running :global(li.row) {
			grid-template-columns: minmax(0, 1.2fr) minmax(0, 1.3fr) minmax(0, 15rem) minmax(0, 6rem);
		}
	}
	.switch a {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
		color: var(--text-2);
		text-decoration: underline;
	}
	.mine {
		display: inline-flex;
		align-items: center;
		min-height: 24px;
		color: var(--text);
	}
</style>
