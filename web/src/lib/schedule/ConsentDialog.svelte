<script lang="ts">
	/**
	 * The question a change sometimes asks before anything is written (Plan 5 D4): the sent plan
	 * goes back to Draft, a task stretches its milestone (to the date it names), or someone's
	 * last work on the project goes and their access with it (gate QA-2, shown as a warning,
	 * naming them). Confirm sends the change again with the consents; Cancel leaves everything
	 * as it was.
	 *
	 * A change that would pass a client date is a different question (D5): `CrossingDialog`.
	 */
	import Dialog from '$lib/ui/Dialog.svelte';
	import { consentSentence, grownSpan } from './change';
	import type { ChangeFlow } from './change.svelte';
	import type { ScheduleView } from './types';

	let {
		flow,
		names = new Map(),
		schedule
	}: {
		flow: ChangeFlow;
		/** People's names by id, to say whose access ends. */
		names?: ReadonlyMap<string, string>;
		/** The loaded window, to name the date a stretched milestone gets. */
		schedule?: ScheduleView;
	} = $props();

	const pending = $derived(flow.pending?.crossing ? null : flow.pending);
	let open = $state(false);
	$effect(() => {
		open = pending !== null;
	});

	const milestoneName = $derived(pending?.bar.milestoneName ?? pending?.bar.name ?? '');
	/** The milestone's span now and after, when a task's new dates stretch it. */
	const stretch = $derived.by(() => {
		const p = pending;
		if (!p || p.bar.kind !== 'task' || !p.parts.dates || !schedule) return {};
		const task = schedule.tasks.find((t) => t.id === p.bar.id);
		const m = task && schedule.milestones.find((x) => x.id === task.milestone_id);
		if (!m) return {};
		const was = { start: m.start, end: m.end };
		return { was, grows: grownSpan(was, p.parts.dates) };
	});
	/** Whose access ends: the person the work is taken from. */
	const person = $derived.by(() => {
		const p = pending;
		if (!p) return null;
		const from = p.parts.assignee?.from ?? (p.bar.people.length === 1 ? p.bar.people[0] : null);
		return from ? (names.get(from) ?? null) : null;
	});
	const sentences = $derived(
		pending?.needs
			.filter((n) => n !== 'removes_access')
			.map((n) => consentSentence(n, { milestoneName, barName: pending.bar.name, ...stretch })) ?? []
	);
	const removal = $derived(
		pending?.needs.includes('removes_access')
			? consentSentence('removes_access', { milestoneName, barName: pending.bar.name, person })
			: null
	);

	/** The plan goes back to draft: the title asks exactly that and the button names it (UI audit 23 Dec, 69). */
	const reverts = $derived(!!pending?.needs.includes('withdraws_sent_plan'));

	function close() {
		flow.cancel();
		open = false;
	}
</script>

{#if pending}
	<Dialog
		bind:open
		title={removal ? 'Before this changes: access ends' : reverts ? 'Take the plan back to draft?' : 'Before this changes'}
		onOpenChange={(o) => {
			if (!o) flow.cancel();
		}}
	>
		{#if removal}
			<p class="warning" role="note"><strong>Access ends.</strong> {removal}</p>
		{/if}
		{#each sentences as s (s)}<p>{s}</p>{/each}
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={close}>Cancel</button>
			<button
				type="button"
				class="btn"
				aria-disabled={flow.saving !== null}
				onclick={async () => {
					open = false;
					await flow.confirm();
				}}>{removal ? 'Confirm and end access' : reverts ? 'Change it and reopen the plan' : 'Confirm'}</button
			>
		</div>
	</Dialog>
{/if}

<style>
	.warning {
		margin: 0 0 var(--space-3);
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--warning);
		border-left-width: 3px;
		border-radius: var(--radius-input);
		color: var(--text-strong);
	}
	.warning strong {
		color: var(--warning);
	}
</style>
