<script lang="ts">
	/**
	 * The client's project page. Its first lines answer "whose turn, what, by when"; then what the
	 * studio does next, who to ask, and one timeline. Files, People and History are pages of their
	 * own. "At risk", studio notes and artists' names never reach this page's data.
	 */
	import { firstName } from '$lib/project/contact';
	import { onMount } from 'svelte';
	import { invalidate } from '$app/navigation';
	import { page } from '$app/state';
	import { istToday, rowDay } from '$lib/format';
	import type { ClientProgress } from '$lib/home/types';
	import type { ClientMilestone, ClientPlan, ClientProject, DateChange } from '$lib/project/types';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import ProjectTabs from '$lib/project/ProjectTabs.svelte';
	import { clientHead } from '$lib/project/head';
	import Status from '$lib/ui/Status.svelte';
	import FinalsCard from './FinalsCard.svelte';
	import Steps from './Steps.svelte';
	import Still from './Still.svelte';
	import TurnCard from './TurnCard.svelte';
	import type { PlanQuestion, ReviewStateClient } from './types';
	import { askWhom, deliveryLine, extraWaits, lateLine, mailTo, nextLine, recordedLine, roundsLine, roundsNear, versionName, withdrawnFinalLine } from './words';

	let { id, project, others, milestones, plan, dateChanges, progress, review, questions, can }: {
		id: string;
		/** Their other running projects. */
		others: { id: string; name: string }[];
		project: ClientProject;
		milestones: ClientMilestone[];
		plan: ClientPlan;
		dateChanges: DateChange[];
		progress: ClientProgress;
		review: ReviewStateClient | null;
		questions: PlanQuestion[];
		can: string[];
	} = $props();

	onMount(() => {
		// Coming back to the window reloads what waits (Plan 6 D18), beside the live updates.
		const refresh = () => {
			if (document.visibilityState === 'visible') invalidate('app:client-progress');
		};
		document.addEventListener('visibilitychange', refresh);
		return () => document.removeEventListener('visibilitychange', refresh);
	});

	const me = $derived(page.data.me);
	const userId = $derived<string>(me?.user_id ?? '');
	const previewing = $derived(!!me?.preview_of);
	/** The same head as on Files, History and People. */
	const head = $derived(clientHead(project, progress, others));
	const today = $derived(progress.today);
	const contact = $derived(progress.contact);
	const email = $derived(mailTo(contact, `About ${project.name}`));
	const finals = $derived(progress.files_ready);
	/** The steps by the names the client reads, for rounds counted on each review step (0125). */
	const stepNames = $derived(Object.fromEntries(milestones.map((m) => [m.id, m.name])));
	/** The review step that waits on the client, for "Feedback rounds on Look: 1 of 2 used". */
	const waitingStep = $derived.by(() => {
		const n = progress.needs_you.find((x) => x.kind === 'review');
		// By the version that waits, not by a name two steps may share.
		const step = n && review?.milestones.find((x) => x.current_version === n.version_id);
		return n && step ? { id: step.milestone_id, name: n.milestone_name ?? '' } : null;
	});
	/** An extra round waits for the studio's yes: who answers it. */
	const asked = $derived(extraWaits(progress, review) ? askWhom(contact) : '');
	const waiting = $derived(progress.needs_you.some((n) => n.can_act));
	const planning = $derived(progress.needs_you.some((n) => n.can_act && n.kind !== 'review'));
	const seen = $derived(can.includes('version.view_shared') ? progress.latest_seen : null);
	const confirmed = $derived(plan.plan_status === 'confirmed' ? plan.snapshot : null);
	const wrong = $derived(mailTo(contact, `${project.name}: the dates were confirmed by mistake`));
	/** Not said again when it is the step that is late; only a confirmed step is promised (11.3). */
	const next = $derived.by(() => {
		const n = progress.next_from_us;
		if (!n || n.milestone_name === project.late?.milestone_name) return null;
		const row = progress.timeline.find((r) => r.name === n.milestone_name);
		return row && !row.agreed ? null : n;
	});
	/** The rounds are said once: beside the Review button when a review waits, else under the steps. */
	const reviewWaits = $derived(progress.needs_you.some((n) => n.can_act && n.kind === 'review'));
	/** A wrong tap is noticed at once or not at all: the line goes after a week. */
	const confirmedOn = $derived(confirmed?.confirmed_at ? istToday(new Date(confirmed.confirmed_at)) : '');
	const fresh = $derived(!!confirmedOn && Date.parse(today) - Date.parse(confirmedOn) <= 7 * 86_400_000);
	/** The Lead Artist's sentence is said once: as the reason of "Late", or as the note. */
	const note = $derived(project.studio_note && project.studio_note.body !== project.late?.reason ? project.studio_note : null);
</script>

<div class="page">
	<PageHeader title={head.title} parent={head.parent} meta={head.meta} />
	<ProjectTabs id={id} side="client" />

	{#if project.on_hold}
		<p class="late" data-testid="on-hold"><Status kind="at_risk" text="On hold since {rowDay(project.on_hold.since, today)}" />
			{#if project.on_hold.reason}<span class="why" data-testid="on-hold-reason">“{project.on_hold.reason}”</span>{/if}
			<span>We'll let you know when we pick it up again, and which dates change.</span></p>
	{/if}
	{#if project.late}
		<p class="late" data-testid="late"><Status kind="at_risk" text="Running late" /> <span>{lateLine(project.late, today, project.delivery_date)}</span></p>
	{/if}
	{#if project.archived}<p>This project is archived. You can read it; nothing can be changed.</p>{/if}

	{#if finals}
		<FinalsCard {id} {userId} ready={finals} main={!waiting} readOnly={previewing} />
	{/if}

	{#if waiting || !finals || progress.needs_you.length > 0}
		<TurnCard {id} {userId} {progress} {plan} {milestones} {dateChanges} {questions} {review} main readOnly={previewing} rounds={roundsNear(project, waitingStep)} />
	{/if}
	<!-- After what is asked of them: the picture never pushes their turn down the page. -->
	{#if seen && !planning && !finals}
		<Still {id} versionId={seen.version_id} name="{seen.milestone_name}, {seen.client_number ? `Version ${seen.client_number}` : 'new version'}" />
	{/if}

	<div class="facts" data-testid="where-things-stand">
		{#if contact}
			<p data-testid="contact-card">
				Questions? <span data-testid="contact-name">{contact.name}</span>
				{#if email}<a href={email} data-testid="contact-email" aria-label="Email {firstName(contact.name)}">Email</a>{/if}
			</p>
		{/if}
		<p><a href="/help" data-testid="need-help">Need help?</a></p>
	</div>
	{#if project.plan_update === 'not_sent'}
		<p class="line" data-testid="plan-update">The studio is changing the plan. You get the new dates here to confirm.</p>
	{/if}
	{#if note}
		<p class="line" id="studio-note" data-testid="studio-note">
			From the studio, {rowDay(istToday(new Date(note.posted_at)), today)}: {note.body}
		</p>
	{/if}
	{#if progress.withdrawn_finals.length > 0}
		<ul id="finals-withdrawn" class="withdrawn" aria-label="Finals taken back" data-testid="finals-withdrawn">
			{#each progress.withdrawn_finals as f (f.client_number)}<li>{withdrawnFinalLine(f, today)}</li>{/each}
		</ul>
	{/if}

	<section class="steps" aria-labelledby="steps-h">
		<div class="head">
			<h2 id="steps-h">Steps</h2>
			{#if progress.timeline.length > 0}<span>Date</span><span class="status-h">Status</span>{/if}
		</div>
		{#if next}<p class="next" data-testid="next-from-us">{nextLine(next, today)}</p>{/if}
		{#if progress.timeline.length === 0}
			<p>The studio is still planning this project.</p>
			<!-- Shared before the plan was sent: there is no step to carry the link. -->
			{#if seen}<p><a class="early" href="/projects/{id}/versions/{seen.version_id}">{versionName(seen)}</a></p>{/if}
		{:else}
			<Steps {id} {progress} {project} {review} />
		{/if}
		{#if confirmed?.on_behalf}
			<p class="agreed" data-testid="plan-confirmed">
				{recordedLine('Dates agreed', confirmed.on_behalf, today)}{confirmed.on_behalf.note ? `: “${confirmed.on_behalf.note}”` : ''}
				{#if email}<a href={email}>Not right? Email {firstName(contact!.name)}</a>{/if}
			</p>
		{:else if confirmedOn}
			<p class="agreed" data-testid="plan-confirmed">
				Dates confirmed {rowDay(confirmedOn, today)}.
				{#if fresh && wrong && can.includes('plan.confirm')}<a href={wrong}>Confirmed by mistake? Email {firstName(contact!.name)}</a>{/if}
			</p>
		{/if}
		{#if !reviewWaits || asked}<p class="agreed" data-testid="rounds-used">{roundsLine(project, asked, stepNames)}</p>{/if}
	</section>

</div>

<style>
	.page {
		max-width: 720px;
		margin: 0 auto;
	}
	p {
		margin: 0 0 var(--space-3);
	}
	.late {
		margin-bottom: var(--space-5);
	}
	.late span {
		margin-left: var(--space-1);
	}
	.facts {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-6);
		margin: 0 0 var(--space-2);
	}
	.facts p {
		display: inline-flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-2);
		min-height: var(--hit);
		margin: 0;
	}
	.facts a,
	.early,
	.agreed a {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
	}
	.line {
		white-space: pre-line;
	}
	.withdrawn {
		margin: 0 0 var(--space-3);
		padding: 0;
		list-style: none;
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	.steps {
		margin-top: var(--space-5);
	}
	/* The columns of Steps. */
	.head {
		display: grid;
		grid-template-columns: minmax(0, 1.6fr) minmax(0, 0.8fr) minmax(0, 1fr);
		gap: var(--space-4);
		padding-bottom: var(--space-2);
		border-bottom: 1px solid var(--border);
		color: var(--text-2);
		font: var(--t-label);
	}
	h2 {
		margin: 0;
		font: inherit;
		color: inherit;
	}
	.steps > p {
		margin: var(--space-3) 0 0;
	}
	.steps > p.next {
		margin: var(--space-3) 0 var(--space-1);
		color: var(--text-strong);
	}
	.agreed {
		font: var(--t-label);
		font-weight: 400;
	}
	@media (max-width: 767px) {
		.head {
			grid-template-columns: minmax(0, 1fr) auto;
		}
		/* On a phone the state sits under each row: its heading would stand alone. */
		.status-h {
			display: none;
		}
	}
</style>
