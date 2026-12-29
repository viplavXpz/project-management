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

	let { statuses, lostReasons = [], today, done, cancel }: {
		statuses: StatusDef[];
		lostReasons?: string[];
		today: string;
		done: (value: SetStatusBody) => void;
		cancel: () => void;
	} = $props();

	/** A move from Call back or Mail brochure to these clears the next action (the server's
	 *  `clear_on_give_up`). */
	const GIVE_UP = ['NR', 'FOK'];
	let code = $state('');
	const def = $derived(statuses.find((s) => s.code === code));
	// The ticked people are on many statuses: a reason is asked for whenever the status closes the lead.
	const asks = $derived(def ? statusNeedsMore(def, 'MS') : false);
</script>

<Field label="New status" width="full">
	{#snippet children(a)}<Select value={code} options={bulkStatuses(statuses)} placeholder="Choose…" onValueChange={(v) => (code = v)} {...a.kit} />{/snippet}
</Field>
{#if def}
	<!-- The ticked people's next actions (the owner's rule, 14 Dec): kept, removed by a close. -->
	<p class="next-line" data-testid="bulk-next-line">{def.lane === 'closed' ? 'Next actions are removed.' : GIVE_UP.includes(def.code) ? 'Next actions stay, except on Call back and Mail brochure leads, which lose theirs.' : 'Next actions stay.'}</p>
{/if}
{#if def && asks}
	<StatusForm {def} from="MS" {lostReasons} {today} submitLabel="Apply" onsubmit={done} oncancel={cancel} />
{:else}
	<ActionButton action={{ label: 'Apply', onclick: () => def && done({ code: def.code }), reason: def ? undefined : 'Choose a status first.', testid: 'bulk-status-apply' }} />
{/if}

<style>
	.next-line {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
