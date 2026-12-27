<!--
	The head of a project for the studio, the same on every tab: name, where it stands (health, on
	hold, delivered), the facts line, "Record the client's answer", the "..." menu and the tabs.
	The page says what the buttons do.
-->
<script lang="ts">
	import { page } from '$app/state';
	import { ownPlace } from '$lib/shell/items';
	import { rowDay } from '$lib/format';
	import type { StudioHead } from '$lib/project/head';
	import ProjectTabs from '$lib/project/ProjectTabs.svelte';
	import { roundsUsedLine } from '$lib/review/round-lines';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Status from '$lib/ui/Status.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import { healthText } from './things';
	import { loadTwinStarts, twinName } from './twins';

	let { id, head, menu = [], message = '', people = true, onsaid }: {
		id: string;
		head: StudioHead;
		/** The "..." items. */
		menu?: MenuEntry[];
		/** Why something of the "..." was refused. */
		message?: string;
		/** Whether the person may open the People page (the tab). */
		people?: boolean;
		/** Opens "Record the client's answer"; without it the button is not offered. */
		onsaid?: () => void;
	} = $props();

	const project = $derived(head.project);
	const today = $derived(head.today);
	/** Back goes to the person's own place: not "Home" to someone who has none. */
	const back = $derived(page.data.me ? ownPlace(page.data.me) : { label: 'Home', href: '/' });
	/** The steps' names, for "Look 1 of 2" when each review step has its rounds (0125). */
	const stepNames = $derived(Object.fromEntries((project.step_rounds ?? []).map((s) => [s.milestone_id, s.milestone_name ?? ''])));
	// Another project with the same name: the title says when this one was started (UI audit, round 2, 26).
	let starts = $state<Record<string, string>>({});
	$effect(() => {
		void loadTwinStarts().then((s) => (starts = s));
	});
	const title = $derived(twinName(project.name, starts[id], today));
</script>

<PageHeader {title} parent={back} {menu} menuGuide={onsaid ? undefined : 'record-decision'}>
	{#snippet status()}
		{#if project.archived}<Status kind="not_started" text="Archived" />
		{:else if project.on_hold}<span data-testid="head-on-hold"><Status kind="on_hold" text="On hold since {rowDay(project.on_hold.since, today)}" /></span>
		{:else if project.stage === 'delivered'}<span data-testid="head-delivered"><Status kind="done" text={head.deliveredOn ? `Delivered ${rowDay(head.deliveredOn, today)}` : 'Delivered'} /></span>
		{:else if project.health !== 'on_track'}<span class="health" data-testid="health"><Status kind={project.health} text={healthText(project.health, project.health_reason, today)} /></span>{/if}
	{/snippet}
	{#snippet meta()}
		{project.client_company_name}{#if project.stage !== 'delivered'}{' · '}{project.delivery_date ? `delivery ${rowDay(project.delivery_date, today)}` : 'no delivery date yet'}{/if}{' · '}<span data-testid="rounds-used">{roundsUsedLine(project, stepNames)}</span>{#if head.lead}{' · '}<span data-testid="led-by">led by {head.lead.name}</span>{/if}
	{/snippet}
	{#snippet side()}
		{#if onsaid}<button type="button" class="btn quiet" data-guide="record-decision" onclick={onsaid}>Record the client's answer</button>{/if}
	{/snippet}
</PageHeader>
<ProjectTabs {id} side="studio" {people} />
<FormMessage {message} />

<style>
	/* On a phone a long "At risk: ..." reads as a warning line, not a pill blown up into a blob, and
	   stands clear of the line under it (UI audit 23 Dec, 43). */
	@media (max-width: 767px) {
		span.health {
			display: block;
			margin-bottom: var(--space-1);
		}
		span.health :global(.ui-pill.ui-pill) {
			align-items: flex-start;
			height: auto;
			padding: 0;
			border-radius: 0;
			background: none;
			white-space: normal;
		}
		span.health :global(.ui-pill.ui-pill > svg) {
			margin-top: 3px;
		}
	}
</style>
