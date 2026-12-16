<!--
	The studio's project head on Versions, Files and History: the same head as the overview, with
	"Record the client's answer" opens here, on the page the person is on. People is its own page (a tab like
	the others). The rare things in "..." live on the overview and open there.
-->
<script lang="ts">
	import { page } from '$app/state';
	import type { StudioHead } from '$lib/project/head';
	import { projectCaps } from '$lib/project/versions';
	import ClientSaid from '$lib/said/ClientSaid.svelte';
	import type { MenuEntry } from '$lib/ui/types';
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
	const hasPeople = $derived(!!(head.projectPeople || head.studioPeople || head.contact || head.lead));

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
	people={hasPeople}
	onsaid={canRecord && !previewing ? () => (said = true) : undefined}
/>
<h2 class="sr-only">{section}</h2>

<ClientSaid bind:open={said} projectId={id} />
