<script lang="ts">
	/**
	 * "Set next action" (CRM feedback, 14 Dec): the day, a time, what to do and what we are
	 * waiting for, on its own, with no call and no status change. Also the "What next?" asked
	 * after an Email or WhatsApp action is done. 17 Dec: the form of every other dialog (labels on
	 * top, Cancel then Save at the right, the phone sheet's buttons at its foot) and it asks before
	 * throwing away a change.
	 */
	import { invalidateAll } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { askToClose } from '$lib/ui/unsaved.svelte';
	import { repZone } from '../rep-zone';
	import { PEOPLE_MESSAGES } from './messages';
	import NextActionGroup from './NextActionGroup.svelte';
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
	let dayError = $state('');
	let error = $state('');
	// What the dialog opened with: a change from it asks before it is thrown away.
	let start = $state('');
	const now = $derived(JSON.stringify([day, time, action, waitingFor.trim()]));
	const dirty = $derived(open && !mutator.busy && start !== '' && now !== start);

	// Each opening starts from the lead's current next action. Only `open` and the lead are read
	// here: reading the fields too would put them back on every change.
	$effect(() => {
		if (!open) return;
		const from = {
			day: person.follow_up_on ?? '',
			time: person.follow_up_time?.slice(0, 5) ?? '',
			action: person.follow_up_action ?? ('call' as NextAction),
			waitingFor: person.waiting_for ?? ''
		};
		day = from.day;
		time = from.time;
		action = from.action;
		waitingFor = from.waitingFor;
		start = JSON.stringify([from.day, from.time, from.action, from.waitingFor.trim()]);
		error = dayError = '';
		void loadStatuses(fetch)
			.then((s) => (options = s.waiting_for ?? []))
			.catch(() => {});
	});

	async function cancel() {
		if (!dirty || (await askToClose())) open = false;
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (mutator.busy) return;
		if (!day) {
			dayError = 'Pick the day.';
			return;
		}
		error = dayError = '';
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
			start = '';
			open = false;
			void invalidateAll();
		} else if (r.status === 'error') {
			// What was typed stays (review focus 5).
			error = messageOf(r);
		}
	}
</script>

<Dialog bind:open {title} description="What to do next with {person.name}, and when." dismissible={!mutator.busy} {dirty}>
	<form class="ui-form" onsubmit={save} aria-busy={mutator.busy} novalidate data-testid="set-next-action">
		<NextActionGroup bind:day bind:time bind:action bind:waitingFor {options} {today} error={dayError} />
		<FormMessage message={error} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => void cancel()}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} data-testid="next-action-save">{mutator.busy ? 'Saving…' : 'Save'}</button>
		</div>
	</form>
</Dialog>
