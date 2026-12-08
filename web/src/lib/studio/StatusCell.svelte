<!--
	A milestone's status, changed in place where a person sets it. A review follows its review, a
	milestone with tasks its tasks, and the final delivery is done only when the files are delivered.
-->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import type { StudioMilestone } from '$lib/project/types';
	import InlineEdit from '$lib/ui/InlineEdit.svelte';
	import Status from '$lib/ui/Status.svelte';
	import type { StatusKind } from '$lib/ui/icons';
	import { STATUS_LABEL } from '$lib/format';
	import { stateOf, type Row } from './milestones';

	let { milestone, row, projectId, canEdit }: { milestone: StudioMilestone; row: Row; projectId: string; canEdit: boolean } = $props();

	const state = $derived(stateOf(row));
	const delivery = $derived(milestone.kind === 'delivery');
	const editable = $derived(
		canEdit && milestone.kind !== 'review' && (milestone.tasks ?? []).length === 0 && !(delivery && milestone.status === 'done')
	);
	const states = $derived<StatusKind[]>(delivery ? ['not_started', 'in_progress'] : ['not_started', 'in_progress', 'done']);
</script>

{#if editable}
	<InlineEdit
		as="status"
		label="Status of {milestone.name}"
		value={milestone.status as StatusKind}
		{states}
		save={(status) => sendJson(fetch, 'PUT', `/api/projects/${projectId}/milestones/${milestone.id}/status`, { status })}
		done={(status) => `${milestone.name}: ${STATUS_LABEL[status as keyof typeof STATUS_LABEL].toLowerCase()}`}
	/>
	{#if state.text}<Status kind={state.kind} text={state.text} />{/if}
{:else}
	<Status kind={state.kind} text={state.text} />
	{#if canEdit && milestone.kind === 'review' && milestone.status !== 'done'}
		<!-- Said, so nobody looks for a menu that is not there. -->
		<span class="why" data-testid="status-follows">Follows the client review</span>
	{/if}
{/if}

<style>
	.why {
		display: block;
		margin-top: 2px;
		color: var(--text-2);
		font: var(--t-label);
		white-space: nowrap;
	}
</style>
