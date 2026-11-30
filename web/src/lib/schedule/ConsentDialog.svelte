<script lang="ts">
	/**
	 * The question a change sometimes asks before anything is written (Plan 5 D4): the sent plan
	 * goes back to Draft, or a task stretches its milestone. Confirm sends the change again
	 * with the consent; Cancel leaves everything as it was.
	 *
	 * A change that would pass a client date is a different question (D5): until the choices
	 * "Ask the client" and "They already agreed: record it" arrive, the dialog says so and
	 * leaves it to the project page, with the two small helps: give it to someone free, or
	 * split it into tasks.
	 */
	import Dialog from '$lib/ui/Dialog.svelte';
	import { formatDay, formatRange } from './dates';
	import { consentSentence } from './change';
	import type { ChangeFlow } from './change.svelte';

	let {
		flow,
		names,
		free
	}: {
		flow: ChangeFlow;
		names: ReadonlyMap<string, string>;
		/** Who has nothing booked on those days. */
		free: (span: { start: string; end: string }) => string[];
	} = $props();

	const pending = $derived(flow.pending);
	let open = $state(false);
	$effect(() => {
		open = pending !== null;
	});

	const milestoneName = $derived(
		pending?.crossing?.milestone_name ?? pending?.bar.milestoneName ?? pending?.bar.name ?? ''
	);
	const sentences = $derived(
		pending?.needs.map((n) => consentSentence(n, { milestoneName, barName: pending.bar.name })) ?? []
	);
	const freeNames = $derived.by(() => {
		if (!pending?.crossing) return [];
		const span = pending.parts.dates ?? { start: pending.bar.start, end: pending.bar.end };
		return free(span)
			.map((id) => names.get(id))
			.filter((n): n is string => !!n);
	});
	const freeSpan = $derived(
		pending?.parts.dates ? formatRange(pending.parts.dates.start, pending.parts.dates.end) : ''
	);

	function close() {
		flow.cancel();
		open = false;
	}
</script>

{#if pending}
	<Dialog
		bind:open
		title={pending.crossing ? 'Past the client date' : 'Before this changes'}
		onOpenChange={(o) => {
			if (!o) flow.cancel();
		}}
	>
		{#if pending.crossing}
			{@const c = pending.crossing}
			<p>
				{c.milestone_name}'s client date is {formatDay(c.agreed)}. This change moves its end to
				{formatDay(c.wanted)}, so nothing was changed.
			</p>
			{#if c.blocked === 'plan_sent'}
				<p>The plan is waiting for the client's confirmation. Dates can move past a client date once they confirm.</p>
			{:else if c.blocked === 'request_pending'}
				<p>A change to this date is already waiting for the client.</p>
			{/if}
			<p>
				<a href="/projects/{pending.bar.projectId}#milestone-{c.milestone}">Open {c.milestone_name} on the project page</a>
				to ask the client, or to record that they agreed.
			</p>
			{#if freeNames.length}
				<p class="muted">Or keep the date: free {freeSpan}: {freeNames.join(', ')}.</p>
			{/if}
			<p class="muted">
				<a href="/projects/{pending.bar.projectId}#milestone-{c.milestone}">Split it into tasks →</a>
			</p>
			<div class="ui-dialog__actions">
				<button type="button" class="btn secondary" onclick={close}>Cancel</button>
			</div>
		{:else}
			{#each sentences as s (s)}<p>{s}</p>{/each}
			<div class="ui-dialog__actions">
				<button type="button" class="btn secondary" onclick={close}>Cancel</button>
				<button
					type="button"
					class="btn"
					aria-disabled={flow.saving !== null}
					onclick={async () => {
						open = false;
						await flow.confirm();
					}}>Confirm</button
				>
			</div>
		{/if}
	</Dialog>
{/if}
