<script lang="ts">
	/**
	 * "Set next action" (CRM feedback, 14 Dec): the day, a time, what to do and what we are
	 * waiting for, on its own, with no call and no status change. Also the "What next?" asked
	 * after an Email or WhatsApp action is done.
	 */
	import { invalidateAll } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import { timeOptions } from '$lib/admin/hours';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { repZone } from '../rep-zone';
	import { PEOPLE_MESSAGES } from './messages';
	import NextActionFields from './NextActionFields.svelte';
	import type { NextAction } from './next-action';
	import { loadStatuses } from './statuses';

	let {
		person,
		open = $bindable(false),
		title = 'Set next action'
	}: {
		person: {
			id: string;
			name: string;
			updated_at?: string | null;
			follow_up_on: string | null;
			follow_up_time: string | null;
			follow_up_action?: NextAction | null;
			waiting_for?: string | null;
		};
		open?: boolean;
		title?: string;
	} = $props();

	const mutator = createMutator();
	const today = $derived(repZone.today());
	let day = $state('');
	let time = $state('');
	let action = $state<NextAction>('call');
	let waitingFor = $state('');
	let options = $state<string[]>([]);
	let error = $state('');

	// Each opening starts from the lead's current next action.
	$effect(() => {
		if (!open) return;
		day = person.follow_up_on ?? '';
		time = person.follow_up_time?.slice(0, 5) ?? '';
		action = person.follow_up_action ?? 'call';
		waitingFor = person.waiting_for ?? '';
		error = '';
		void loadStatuses(fetch)
			.then((s) => (options = s.waiting_for ?? []))
			.catch(() => {});
	});

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (!day) {
			error = 'Pick the day.';
			return;
		}
		error = '';
		const r = await mutator.run(
			() =>
				sendJson(fetch, 'PATCH', `/api/sales/people/${person.id}`, {
					updated_at: person.updated_at,
					follow_up_on: day,
					follow_up_time: time ? `${time}:00` : null,
					follow_up_action: action,
					waiting_for: waitingFor.trim() || null
				}),
			{ done: 'Next action set', messages: PEOPLE_MESSAGES, invalidate: false }
		);
		if (r.status === 'ok') {
			open = false;
			void invalidateAll();
		} else if (r.status === 'error') {
			// What was typed stays (review focus 5).
			error = messageOf(r);
		}
	}

	const times = $derived(timeOptions([time].filter(Boolean)));
</script>

<Dialog bind:open {title} description="What to do next with {person.name}, and when.">
	<form class="form" onsubmit={save} data-testid="set-next-action">
		<div class="row">
			<span class="label">On</span>
			<div class="when">
				<DatePicker bind:value={day} label="Next action day" min={today} {today} placeholder="Pick a date" />
				<Select bind:value={time} label="Next action time" placeholder="Any time" options={times} testid="next-time" />
			</div>
		</div>
		<NextActionFields bind:action bind:waitingFor {options} />
		{#if error}<FormMessage message={error} />{/if}
		<div class="actions">
			<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} data-testid="next-action-save">Save</button>
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
		</div>
	</form>
</Dialog>

<style>
	.form {
		display: grid;
		gap: var(--space-3);
	}
	.row {
		display: grid;
		grid-template-columns: 6.5rem minmax(0, 1fr);
		align-items: center;
		gap: var(--space-2);
	}
	.label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.when {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.actions {
		display: flex;
		gap: var(--space-2);
	}
</style>
