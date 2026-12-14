<script lang="ts">
	/**
	 * The Status choice of the bulk bar: the same list and the same extra questions as the Status
	 * cell. A status that needs a day, a meeting time or a reason asks for it here (`StatusForm`, the
	 * lead page's rules), and the answer is applied to every ticked person.
	 */
	import Select from '$lib/ui/Select.svelte';
	import type { SetStatusBody, StatusDef } from '../types';
	import { pickableStatuses, statusNeedsMore } from './columns';
	import StatusForm from './StatusForm.svelte';

	let { statuses, lostReasons = [], today, done, cancel }: {
		statuses: StatusDef[];
		lostReasons?: string[];
		today: string;
		done: (value: SetStatusBody) => void;
		cancel: () => void;
	} = $props();

	let code = $state('');
	const def = $derived(statuses.find((s) => s.code === code));
	// The ticked people are on many statuses: a reason is asked for whenever the status closes the lead.
	const asks = $derived(def ? statusNeedsMore(def, 'MS') : false);
</script>

<Select label="New status" value={code} options={pickableStatuses(statuses)} placeholder="Choose…" onValueChange={(v) => (code = v)} />
{#if def}
	<!-- The ticked people's next actions (the owner's rule, 14 Dec): kept, removed by a close. -->
	<p class="next-line" data-testid="bulk-next-line">{def.lane === 'closed' ? 'Next actions are removed.' : 'Next actions stay.'}</p>
{/if}
{#if def && asks}
	<StatusForm {def} from="MS" {lostReasons} {today} submitLabel="Apply" onsubmit={done} oncancel={cancel} />
{:else if def}
	<button type="button" class="btn" onclick={() => done({ code: def.code })} data-testid="bulk-status-apply">Apply</button>
{/if}

<style>
	.next-line {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
