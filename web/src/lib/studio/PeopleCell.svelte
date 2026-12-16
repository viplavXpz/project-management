<!--
	Who works on a milestone, changed in place: a row's cell and the panel's line. Someone losing the
	project with their last work here is named and asked about first. With tasks, the people come from
	the tasks.
-->
<script lang="ts">
	import { personHint } from '$lib/project/person-hint';
	import { sendJson } from '$lib/api/client';
	import { askAccessEnds } from '$lib/project/access-ends';
	import type { Person, StudioMilestone } from '$lib/project/types';
	import InlineEdit from '$lib/ui/InlineEdit.svelte';

	let { milestone, projectId, people, canAssign }: { milestone: StudioMilestone; projectId: string; people: Person[]; canAssign: boolean } = $props();

	const tasks = $derived(milestone.tasks ?? []);
	const mine = $derived(milestone.assignees ?? []);
	// Someone whose access ended stays visible, so they can be taken off; nobody new is offered them.
	const options = $derived([
		...people.map((p) => ({ value: p.user_id, label: p.name, hint: personHint(p) || undefined })),
		...mine
			.filter((a) => !people.some((p) => p.user_id === a.user_id))
			.map((a) => ({ value: a.user_id, label: a.name.endsWith('(deactivated)') ? a.name : `${a.name} (access ended)` }))
	]);
	const fromTasks = $derived([...new Set(tasks.map((t) => t.assignee?.name).filter((n): n is string => !!n))]);
	const url = $derived(`/api/projects/${projectId}/milestones/${milestone.id}/assignees`);

	async function save(user_ids: string[]): Promise<Response | null> {
		const put = (accept: boolean) => sendJson(fetch, 'PUT', url, accept ? { user_ids, accept_access_ends: true } : { user_ids });
		const res = await put(false);
		if (res.status !== 409) return res;
		const code = ((await res.clone().json().catch(() => null)) as { error?: string } | null)?.error ?? null;
		const agreed = await askAccessEnds({ status: 'error', message: '', code, res: res.clone() });
		return agreed === null ? res : agreed ? put(true) : null;
	}
</script>

{#if tasks.length > 0}
	<span>{fromTasks.join(', ') || (canAssign ? 'Not assigned' : '')}</span>
{:else if canAssign}
	<!-- Nobody yet: a quiet outlined button (one line) that says what it does. -->
	<span class="assign" class:empty={mine.length === 0} data-guide="assign">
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
