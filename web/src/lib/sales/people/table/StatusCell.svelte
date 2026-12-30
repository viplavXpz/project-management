<script lang="ts">
	/**
	 * The Status cell. Shown: the status's name, whole. No "Late" pill: a table shows a late
	 * follow-up by the orange date in Next action (29 Dec; Today says it under the name). Edited: a picker of the studio's statuses; one that
	 * needs a day, a meeting time or a reason asks for it in its own dialog (`StatusForm`, the
	 * lead page's rules) before anything is sent.
	 */
	import ChoiceCell from '$lib/ui/table/edit/ChoiceCell.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import LeadStatus from './LeadStatus.svelte';
	import type { SetStatusBody, StatusDef } from '../types';
	import { type PersonRow, type StatusValue, pickableStatuses, statusNeedsMore } from './columns';
	import StatusForm from './StatusForm.svelte';
	import { leavesMeeting } from '../meeting-guards';

	let { row, statuses, lostReasons = [], today, editor }: {
		row: PersonRow;
		statuses: StatusDef[];
		lostReasons?: string[];
		today: string;
		/** Present while the cell is being edited. */
		editor?: { save: (value: unknown, move?: 'down' | 'right' | 'stay') => void; cancel: () => void };
	} = $props();

	const label = $derived(statuses.find((s) => s.code === row.status)?.label ?? row.status_label ?? row.status);
	// Today's rows may not carry the lane: the status's own.
	const lane = $derived(statuses.find((s) => s.code === row.status)?.lane ?? row.lane);
	let asking = $state<StatusDef | null>(null);
	let open = $state(true);

	function pick(code: string, move: 'down' | 'up' | 'left' | 'right' | 'stay') {
		const def = statuses.find((s) => s.code === code);
		if (!def) return editor?.cancel();
		// With a next action the form opens too: it says whether saving keeps or clears it. So does
		// leaving a meeting status: it may have an invitation out (the form looks).
		if (statusNeedsMore(def, row.status) || row.follow_up_on || leavesMeeting({ lane }, def)) {
			asking = def;
			open = true;
			return;
		}
		editor?.save({ code } satisfies StatusValue, move === 'up' || move === 'left' ? 'stay' : move);
	}
	function answered(body: SetStatusBody & { cancel_meeting_id?: string }) {
		asking = null;
		editor?.save(body satisfies StatusValue, 'stay');
	}
</script>

{#if !editor}
	<LeadStatus {label} />
{:else if !asking}
	<ChoiceCell value={row.status} options={pickableStatuses(statuses, row.status)} label="Status, edit" onsave={pick} oncancel={editor.cancel} />
{:else}
	<Dialog
		bind:open
		title="{asking.label}: what happens next?"
		description="{row.name} will be set to {asking.label}."
		onOpenChange={(o) => {
			if (!o) editor.cancel();
		}}
	>
		<StatusForm def={asking} from={row.status} {lostReasons} {today} person={{ ...row, lane }} inDialog onsubmit={answered} oncancel={() => editor.cancel()} />
	</Dialog>
{/if}
