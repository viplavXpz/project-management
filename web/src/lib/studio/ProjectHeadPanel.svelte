<!--
	The studio's project head on Versions, Files and History: the same head as the overview, with
	The People tab and "Record the client's answer" opening here, on the page the person is on. The rare things in "..."
	live on the overview and open there.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import type { StudioHead } from '$lib/project/head';
	import { projectCaps } from '$lib/project/versions';
	import ClientSaid from '$lib/said/ClientSaid.svelte';
	import SidePanel from '$lib/ui/SidePanel.svelte';
	import { usePanel } from '$lib/ui/panel.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import PeoplePanel from './PeoplePanel.svelte';
	import ProjectHead from './ProjectHead.svelte';

	let { id, head, section, menu = [], previewing = false }: {
		id: string;
		head: StudioHead;
		/** The page's name ("Versions"), read out as the heading of what follows the tabs. */
		section: string;
		/** This page's own "..." items, before the project's. */
		menu?: MenuEntry[];
		previewing?: boolean;
	} = $props();

	const caps = $derived(projectCaps(page.data.me ?? null, id));
	const project = $derived(head.project);
	const canRecord = $derived(caps.has('client_decision.record') && !project.archived);
	const canRecordPlan = $derived(canRecord && (head.planStatus === 'sent' || caps.has('plan.send')));
	const hasPeople = $derived(!!(head.projectPeople || head.studioPeople || head.contact));

	let ready = $state(false);
	onMount(() => {
		ready = true;
	});
	let dirty = $state(false);
	const panel = usePanel({ dirty: () => dirty, refresh: true });
	const key = $derived(panel.id === 'people' && hasPeople ? 'people' : null);
	$effect(() => {
		// Nothing typed survives a closed panel.
		if (!key) dirty = false;
	});
	let said = $state(false);

	const overview = $derived(`/projects/${encodeURIComponent(id)}`);
	const all = $derived<MenuEntry[]>(
		previewing
			? []
			: [
					...menu,
					...(caps.has('project.edit') ? [{ label: 'Project details', href: `${overview}?open=details` }] : []),
					...(caps.has('version.share') ? [{ label: 'Sharing and QC', href: `${overview}?open=sharing` }] : []),
					...(caps.has('watermark.manage') ? [{ label: 'Watermark', href: `${overview}?open=media` }] : []),
					...(caps.has('delay_flag.view') ? [{ label: 'Client delays', href: `${overview}?open=delays` }] : []),
					{ label: 'Review rounds', href: `${overview}?open=rounds` }
				]
	);
</script>

<ProjectHead
	{id}
	{head}
	menu={all}
	peopleOpen={key === 'people'}
	onpeople={hasPeople ? () => panel.open('people') : undefined}
	onsaid={canRecord && !previewing ? () => (said = true) : undefined}
/>
<h2 class="sr-only">{section}</h2>

<SidePanel {key} title="People" onclose={panel.close}>
	{#if key === 'people'}
		<PeoplePanel
			projectId={id}
			client={project.client_company_name}
			people={head.projectPeople}
			studioPeople={head.studioPeople}
			contact={head.contact}
			decisionWaits={head.decisionWaits}
			canRecord={canRecordPlan}
			{ready}
			bind:dirty
		/>
	{/if}
</SidePanel>
<ClientSaid bind:open={said} projectId={id} />
