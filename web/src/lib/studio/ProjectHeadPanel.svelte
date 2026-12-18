<!--
	The studio's project head on Versions, Files, History and Team: the same head and the same "..."
	as the overview (`project-menu.svelte.ts`). "Record the client's answer" opens here, on the page the
	person is on; holding and resuming the project open on the overview, where the dates are.
-->
<script lang="ts">
	import { page } from '$app/state';
	import type { StudioHead } from '$lib/project/head';
	import { projectCaps } from '$lib/project/versions';
	import ClientSaid from '$lib/said/ClientSaid.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import { createProjectMenu, recordsInHeader } from './project-menu.svelte';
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
	const canRecord = $derived(caps.has('client_decision.record') && !head.project.archived && !previewing);
	const hasPeople = $derived(!!(head.projectPeople || head.studioPeople || head.contact || head.lead));

	let said = $state(false);
	const project = createProjectMenu({
		id: () => id,
		head: () => head,
		can: (cap) => caps.has(cap),
		previewing: () => previewing,
		mutator: useMutator(),
		onsaid: () => (said = true)
	});
</script>

<ProjectHead
	{id}
	{head}
	menu={previewing ? [] : [...menu, ...project.items]}
	message={project.message}
	people={hasPeople}
	onsaid={canRecord && recordsInHeader(head) ? () => (said = true) : undefined}
/>
<h2 class="sr-only">{section}</h2>

<ClientSaid bind:open={said} projectId={id} />
