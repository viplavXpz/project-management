<!--
	A milestone's dates, changed in place. A date past the agreed one never moves by itself: it opens
	the question to the client. New dates carry the ones this row showed, so a colleague's change is
	never overwritten (the server answers `milestone_changed`).
-->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import type { StudioMilestone } from '$lib/project/types';
	import InlineEdit from '$lib/ui/InlineEdit.svelte';
	import type { DayRange } from '$lib/ui/types';
	import { askPlanChange, changesPlan } from './plan-change';

	let { milestone, projectId, planStatus, canEdit, onlater }: {
		milestone: StudioMilestone;
		projectId: string;
		planStatus: string;
		canEdit: boolean;
		/** The chosen end lies after the agreed date: ask the client. */
		onlater: (to: string) => void;
	} = $props();

	const change = $derived({ what: 'edit' as const, shown: milestone.kind !== 'internal' });

	// The dates this row stands on: the page's, or the ones just saved while it is still loading.
	let stands = $state<DayRange>({ start: '', end: '' });
	$effect.pre(() => {
		stands = { start: milestone.planned_start, end: milestone.planned_end };
	});

	async function save(v: DayRange): Promise<Response | null> {
		if (milestone.agreed_date && v.end > milestone.agreed_date) {
			onlater(v.end);
			return null;
		}
		if (!(await askPlanChange(planStatus, change))) return null;
		const res = await sendJson(fetch, 'PATCH', `/api/projects/${projectId}/milestones/${milestone.id}`, {
			planned_start: v.start,
			planned_end: v.end,
			expected: { planned_start: stands.start, planned_end: stands.end }
		});
		if (res.ok) stands = { ...v };
		return res;
	}
</script>

<InlineEdit
	as="dates"
	guide="milestone-dates"
	label="Dates of {milestone.name}"
	value={{ start: milestone.planned_start, end: milestone.planned_end }}
	readonly={!canEdit}
	undo={!changesPlan(planStatus, change)}
	{save}
	done="Dates saved"
/>
