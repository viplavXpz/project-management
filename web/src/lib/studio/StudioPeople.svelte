<!-- Who is on the project, for the studio: a page like the other tabs, with the people first and the invitation behind a button. -->
<script lang="ts">
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import type { StudioHead } from '$lib/project/head';
	import { projectCaps } from '$lib/project/versions';
	import PeoplePanel from './PeoplePanel.svelte';
	import ProjectHeadPanel from './ProjectHeadPanel.svelte';

	let { data }: { data: { id: string; head: StudioHead; name: string; previewing: boolean } } = $props();

	const caps = $derived(projectCaps(page.data.me ?? null, data.id));
	const head = $derived(data.head);
	const canRecordPlan = $derived(caps.has('client_decision.record') && !head.project.archived && (head.planStatus === 'sent' || caps.has('plan.send')));
	let ready = $state(false);
	onMount(() => (ready = true));
	let dirty = $state(false);
</script>

<div class="page">
	<ProjectHeadPanel id={data.id} {head} section="People" previewing={data.previewing} />
	<div class="people">
		<PeoplePanel
			projectId={data.id}
			client={head.project.client_company_name}
			people={head.projectPeople}
			studioPeople={head.studioPeople}
			contact={head.contact}
			lead={head.lead}
			me={page.data.me?.user_id ?? ''}
			decisionWaits={head.decisionWaits}
			canRecord={canRecordPlan}
			ready={ready && !data.previewing}
			bind:dirty
		/>
	</div>
</div>

<style>
	/* Studio people and the client's people sit side by side on a laptop. */
	@media (min-width: 1024px) {
		.people {
			display: grid;
			grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
			gap: 0 var(--space-7);
			align-items: start;
		}
	}
</style>
