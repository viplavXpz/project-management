<script lang="ts">
	/**
	 * The Status choice of the bulk bar: the same list and the same extra questions as the Status
	 * cell. A status that needs a day, a meeting time or a reason asks for it here (`StatusForm`, the
	 * lead page's rules), and the answer is applied to every ticked person.
	 *
	 * "New status" is the box's visible heading, and Apply is drawn from the start, greyed with its
	 * reason until a status is chosen (round 5, 8.11: the box held only "Choose…" and an X).
	 */
	import ActionButton from '$lib/ui/ActionButton.svelte';
	import Field from '$lib/ui/Field.svelte';
	import Select from '$lib/ui/Select.svelte';
	import type { SetStatusBody, StatusDef } from '../types';
	import { bulkStatuses, statusNeedsMore } from './columns';
	import StatusForm from './StatusForm.svelte';
	import KeepNextAction from '../KeepNextAction.svelte';
	import { bulkNextLine, withKeep, type BulkLead } from '../next-action-line';

	let { statuses, picked = null, lostReasons = [], today, done, cancel }: {
		/** The ticked leads; null when the page does not hold them all ("all matching"). */
		picked?: BulkLead[] | null;
		statuses: StatusDef[];
		lostReasons?: string[];
		today: string;
		done: (value: SetStatusBody) => void;
		cancel: () => void;
	} = $props();

	let code = $state('');
	const def = $derived(statuses.find((s) => s.code === code));
	/** The switch, forgotten when another status is chosen. */
	let choice = $state<boolean | null>(null);
	const line = $derived(bulkNextLine(def, picked, choice));
	const send = (body: SetStatusBody) => done(withKeep(body, line));
	// The ticked people are on many statuses: a reason is asked for whenever the status closes the lead.
	const asks = $derived(def ? statusNeedsMore(def, 'MS') : false);
</script>

<Field label="New status" width="full">
	{#snippet children(a)}<Select value={code} options={bulkStatuses(statuses)} placeholder="Choose…" onValueChange={(v) => ((code = v), (choice = null))} {...a.kit} />{/snippet}
</Field>
<!-- The ticked people's next actions: kept or cleared, with the same switch as one lead's. -->
{#if line}<KeepNextAction {line} bind:keep={choice} />{/if}
{#if def && asks}
	<StatusForm {def} from="MS" {lostReasons} {today} submitLabel="Apply" onsubmit={send} oncancel={cancel} />
{:else}
	<ActionButton action={{ label: 'Apply', onclick: () => def && send({ code: def.code }), reason: def ? undefined : 'Choose a status first.', testid: 'bulk-status-apply' }} />
{/if}
