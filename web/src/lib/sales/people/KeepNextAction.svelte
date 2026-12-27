<script lang="ts">
	/**
	 * A status that needs no follow-up, on a lead with a next action (the owner's rule, 14 Dec):
	 * say so and let the rep remove it. Kept by default; a closed status removes it by default,
	 * since a closed lead never comes back to Today.
	 *
	 * Into the meeting lane (`meeting`, round 7, 1.1, B22) the default is the server's: a call the
	 * day after the meeting, to log how it went. The lead's own next action can be kept instead
	 * only when it falls after today and before the meeting.
	 */
	import { nextActionText, type NextActionFields } from './next-action';
	import { meetingNextAction } from './status-picker';

	let {
		person,
		closed = false,
		meeting = null,
		keep = $bindable<boolean | null>(null)
	}: {
		person: NextActionFields;
		closed?: boolean;
		/** A move into the meeting lane: the meeting's day (`YYYY-MM-DD`, '' until picked) and
		 *  today, both on the rep's clock. Not for a lead already in the lane (a re-save). */
		meeting?: { day: string; today: string } | null;
		/** The rep's choice; null: the default. */
		keep?: boolean | null;
	} = $props();

	const text = $derived(nextActionText(person));
	const kept = $derived(keep ?? !closed);
	const plan = $derived(meeting ? meetingNextAction(meeting.day, person.follow_up_on, meeting.today) : null);
	/** Kept only while it still can be (the meeting's day may change after Keep). */
	const keptBefore = $derived(!!plan?.keepable && keep === true);
</script>

{#if plan}
	<p class="keep" data-testid="keep-next-action" data-meeting-next={keptBefore ? 'kept' : plan.after}>
		<span>{keptBefore ? `Next action stays: ${text}.` : `Next action: ${plan.text}.`}</span>
		{#if plan.keepable && text}
			<button type="button" class="btn quiet small" onclick={() => (keep = keptBefore ? null : true)} data-testid="keep-next-toggle">
				{keptBefore ? 'Call after the meeting instead' : `Keep ${text} instead`}
			</button>
		{/if}
	</p>
{:else if text}
	<p class="keep" data-testid="keep-next-action">
		<span>{kept ? `Next action stays: ${text}.` : `Next action will be removed: ${text}.`}</span>
		<button type="button" class="btn quiet small" onclick={() => (keep = !kept)} data-testid="keep-next-toggle">
			{kept ? 'Remove it' : 'Keep it'}
		</button>
	</p>
{/if}

<style>
	.keep {
		margin: 0;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
