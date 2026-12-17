<script lang="ts">
	/**
	 * The Status cell. Shown: the status's name, whole, with a separate red "Late" when the
	 * follow-up is late on a lead being worked (UX review 3.5). Edited: a picker of the studio's statuses; one that
	 * needs a day, a meeting time or a reason asks for it in its own dialog (`StatusForm`, the
	 * lead page's rules) before anything is sent.
	 */
	import ChoiceCell from '$lib/ui/table/edit/ChoiceCell.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import LeadStatus from './LeadStatus.svelte';
	import type { SetStatusBody, StatusDef } from '../types';
	import { type PersonRow, type StatusValue, isLate, pickableStatuses, statusNeedsMore } from './columns';
	import StatusForm from './StatusForm.svelte';

	let { row, statuses, lostReasons = [], today, editor }: {
		row: PersonRow;
		statuses: StatusDef[];
		lostReasons?: string[];
		today: string;
		/** Present while the cell is being edited. */
		editor?: { save: (value: unknown, move?: 'down' | 'right' | 'stay') => void; cancel: () => void };
	} = $props();

	const label = $derived(statuses.find((s) => s.code === row.status)?.label ?? row.status_label ?? row.status);
	let asking = $state<StatusDef | null>(null);
	let open = $state(true);

	function pick(code: string, move: 'down' | 'up' | 'left' | 'right' | 'stay') {
		const def = statuses.find((s) => s.code === code);
		if (!def) return editor?.cancel();
		if (statusNeedsMore(def, row.status)) {
			asking = def;
			open = true;
			return;
		}
		editor?.save({ code } satisfies StatusValue, move === 'up' || move === 'left' ? 'stay' : move);
	}
	function answered(body: SetStatusBody) {
		asking = null;
		editor?.save(body satisfies StatusValue, 'stay');
	}
</script>

{#if !editor}
	<LeadStatus {label} late={isLate(row, today)} />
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
		<StatusForm def={asking} from={row.status} {lostReasons} {today} person={row} inDialog onsubmit={answered} oncancel={() => editor.cancel()} />
	</Dialog>
{/if}
