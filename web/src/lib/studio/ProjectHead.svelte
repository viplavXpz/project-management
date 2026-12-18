<!--
	The head of a project for the studio, the same on every tab: name, health, the delivery line,
	"Record the client's answer", the "..." menu and the tabs (People is a page like the others).
	The page says what the buttons do.
-->
<script lang="ts">
	import { page } from '$app/state';
	import { ownPlace } from '$lib/shell/items';
	import { rowDay } from '$lib/format';
	import type { StudioHead } from '$lib/project/head';
	import ProjectTabs from '$lib/project/ProjectTabs.svelte';
	import { roundsUsedLine } from '$lib/review/round-lines';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Status from '$lib/ui/Status.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import { healthText } from './things';

	let { id, head, menu = [], people = true, onsaid }: {
		id: string;
		head: StudioHead;
		/** The "..." items. */
		menu?: MenuEntry[];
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
</script>

<PageHeader title={project.name} parent={back} {menu}>
	{#snippet status()}
		{#if project.archived}<Status kind="not_started" text="Archived" />
		{:else if project.on_hold}<span data-testid="head-on-hold"><Status kind="at_risk" text="On hold" /></span>
		{:else if project.health !== 'on_track'}<span data-testid="health"><Status kind={project.health} text={healthText(project.health, project.health_reason, today)} /></span>{/if}
	{/snippet}
	{#snippet meta()}
		{project.client_company_name}, {project.delivery_date ? `delivery ${rowDay(project.delivery_date, today)}` : 'no delivery date yet'}. <span data-testid="rounds-used">{roundsUsedLine(project, stepNames)}</span>
	{/snippet}
	{#snippet side()}
		{#if onsaid}<button type="button" class="btn quiet" data-guide="record-decision" onclick={onsaid}>Record the client's answer</button>{/if}
	{/snippet}
</PageHeader>
<ProjectTabs {id} side="studio" {people} />
