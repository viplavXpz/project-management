<!--
	The head of a project for the studio, the same on every tab: name, health, the delivery line,
	People, "Client said…", the "..." menu and the tabs. The page says what the buttons do.
-->
<script lang="ts">
	import { rowDay } from '$lib/format';
	import type { StudioHead } from '$lib/project/head';
	import ProjectTabs from '$lib/project/ProjectTabs.svelte';
	import { roundsUsedLine } from '$lib/review/round-lines';
	import Icon from '$lib/ui/Icon.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { PLUS } from '$lib/ui/icons';
	import type { MenuEntry } from '$lib/ui/types';
	import { initials } from './milestones';
	import { healthText } from './things';

	let { id, head, menu = [], peopleOpen = false, onpeople, onsaid }: {
		id: string;
		head: StudioHead;
		/** The "..." items. */
		menu?: MenuEntry[];
		/** The People panel is open. */
		peopleOpen?: boolean;
		/** Opens the People panel on this page; without it there is no People button or tab. */
		onpeople?: () => void;
		/** Opens "Client said…"; without it the button is not offered. */
		onsaid?: () => void;
	} = $props();

	const project = $derived(head.project);
	const today = $derived(head.today);
	const everyone = $derived(head.everyone);
</script>

<PageHeader title={project.name} parent={{ label: 'Home', href: '/' }} {menu}>
	{#snippet status()}
		{#if project.archived}<Status kind="not_started" text="Archived" />
		{:else if project.health !== 'on_track'}<span data-testid="health"><Status kind={project.health} text={healthText(project.health, project.health_reason, today)} /></span>{/if}
	{/snippet}
	{#snippet meta()}
		{project.client_company_name}, {project.delivery_date ? `delivery ${rowDay(project.delivery_date, today)}` : 'no delivery date yet'}. <span data-testid="rounds-used">{roundsUsedLine(project)}</span>
	{/snippet}
	{#snippet side()}
		{#if onpeople}
			<button type="button" class="btn quiet people" data-guide="people" aria-label="People: {everyone.join(', ') || 'nobody yet'}" aria-expanded={peopleOpen} onclick={onpeople}>
				{#if everyone.length > 0}
					<span class="faces" aria-hidden="true">
						{#each everyone.slice(0, 4) as name (name)}<span class="face" data-i={initials(name)}></span>{/each}
						{#if everyone.length > 4}<span class="face" data-i="+{everyone.length - 4}"></span>{/if}
					</span>
					People
				{:else}
					<Icon path={PLUS} size={18} />Add people
				{/if}
			</button>
		{/if}
		{#if onsaid}<button type="button" class="btn quiet" data-guide="record-decision" onclick={onsaid}>Client said…</button>{/if}
	{/snippet}
</PageHeader>
<ProjectTabs {id} side="studio" people={!!onpeople} {peopleOpen} {onpeople} />

<style>
	.faces {
		display: inline-flex;
		padding-left: 4px;
	}
	.face {
		display: grid;
		place-items: center;
		width: 26px;
		height: 26px;
		margin-left: -4px;
		border: 2px solid var(--bg);
		border-radius: var(--radius-round);
		background: var(--surface-3);
		font: var(--t-tiny);
		color: var(--text-strong);
	}
	/* Drawn, not text: the button's name is the people's names. */
	.face[data-i]::before {
		content: attr(data-i);
	}
	.people:hover .face {
		border-color: var(--surface-2);
	}
</style>
