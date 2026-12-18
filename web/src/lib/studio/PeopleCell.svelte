<!--
	Who works on a milestone, changed in place: the side panel's line. Someone losing the
	project with their last work here is named and asked about first. With tasks, the people come from
	the tasks.
-->
<script lang="ts">
	import type { Person, StudioMilestone } from '$lib/project/types';
	import InlineEdit from '$lib/ui/InlineEdit.svelte';
	import { namesFromTasks, peopleOptions, savePeople } from './people-on';

	let { milestone, projectId, people, canAssign }: { milestone: StudioMilestone; projectId: string; people: Person[]; canAssign: boolean } = $props();

	const tasks = $derived(milestone.tasks ?? []);
	const mine = $derived(milestone.assignees ?? []);
	const options = $derived(peopleOptions(milestone, people));
	const save = (ids: string[]) => savePeople(projectId, milestone.id, ids);
</script>

{#if tasks.length > 0}
	<span>{namesFromTasks(milestone).join(', ') || (canAssign ? 'Not assigned' : '')}</span>
{:else if canAssign}
	<!-- Nobody yet: a quiet outlined button (one line) that says what it does. -->
	<span class="assign" class:empty={mine.length === 0}>
		<InlineEdit as="people" label="People on {milestone.name}" value={mine.map((a) => a.user_id)} {options} placeholder="Not assigned · Assign" {save} done="People saved" />
	</span>
{:else}
	<span>{mine.map((a) => a.name).join(', ')}</span>
{/if}

<style>
	/* The compact button's size: 28, 36 on touch (review 4.1, 4.4). */
	.assign.empty :global(.ui-inline) {
		min-height: var(--hit-s);
		min-width: 0;
		padding: 0 var(--space-3);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-input);
		color: var(--text);
		font: var(--t-label);
		white-space: nowrap;
	}
	.assign.empty :global(.ui-inline:hover),
	.assign.empty :global(.ui-inline:focus-visible) {
		border-color: var(--text-2);
		color: var(--text-strong);
	}
	.assign.empty :global(.ui-inline > span) {
		border-bottom: 0;
	}
</style>
