<!--
	The head of a project for the studio, the same on every tab: name, health, the delivery line,
	"Record the client's answer", the "..." menu and the tabs (People is a tab, no button of its own).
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

	let { id, head, menu = [], peopleOpen = false, onpeople, onsaid }: {
		id: string;
		head: StudioHead;
		/** The "..." items. */
		menu?: MenuEntry[];
		/** The People panel is open. */
		peopleOpen?: boolean;
		/** Opens the People panel on this page; without it there is no People tab. */
		onpeople?: () => void;
		/** Opens "Record the client's answer"; without it the button is not offered. */
		onsaid?: () => void;
	} = $props();

	const project = $derived(head.project);
	const today = $derived(head.today);
	/** Back goes to the person's own place: not "Home" to someone who has none. */
	const back = $derived(page.data.me ? ownPlace(page.data.me) : { label: 'Home', href: '/' });
</script>

<PageHeader title={project.name} parent={back} {menu}>
	{#snippet status()}
		{#if project.archived}<Status kind="not_started" text="Archived" />
		{:else if project.health !== 'on_track'}<span data-testid="health"><Status kind={project.health} text={healthText(project.health, project.health_reason, today)} /></span>{/if}
	{/snippet}
	{#snippet meta()}
		{project.client_company_name}, {project.delivery_date ? `delivery ${rowDay(project.delivery_date, today)}` : 'no delivery date yet'}. <span data-testid="rounds-used">{roundsUsedLine(project)}</span>
	{/snippet}
	{#snippet side()}
		{#if onsaid}<button type="button" class="btn quiet" data-guide="record-decision" onclick={onsaid}>Record the client's answer</button>{/if}
	{/snippet}
</PageHeader>
<ProjectTabs {id} side="studio" people={!!onpeople} {peopleOpen} {onpeople} />
