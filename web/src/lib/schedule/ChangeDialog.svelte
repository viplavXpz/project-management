<script lang="ts">
	/**
	 * The Change dialog (Plan 5 D14): the keyboard and single-pointer way to do everything a
	 * drag does (WCAG 2.5.7). It says what the bar is (the details), and changes:
	 * - the start and end dates, with "1 day earlier / later" and "1 week earlier / later"
	 *   buttons for the whole bar and for the end alone;
	 * - the person, from the people work can go to today, or no one (the tray).
	 * Save sends the same request a drag does, so a consent or a client date asks just as it does
	 * after a drag. A refusal is shown here, next to the fields.
	 */
	import Dialog from '$lib/ui/Dialog.svelte';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import BarDetails from './BarDetails.svelte';
	import { assigneeChange, replacementOptions } from './assign';
	import { addDays, daysBetween, formatRange } from './dates';
	import type { ChangeFlow } from './change.svelte';
	import type { ChangeParts } from './drag';
	import type { BarModel } from './layout';
	import type { SchedulePerson } from './types';

	let {
		open = $bindable(false),
		bar,
		flow,
		weekdays,
		holidays,
		today,
		people,
		names
	}: {
		open?: boolean;
		bar: BarModel;
		flow: ChangeFlow;
		weekdays: readonly number[];
		holidays: readonly string[];
		today: string;
		people: SchedulePerson[];
		names: ReadonlyMap<string, string>;
	} = $props();

	// svelte-ignore state_referenced_locally
	let start = $state(bar.start);
	// svelte-ignore state_referenced_locally
	let end = $state(bar.end);
	// A milestone with several people: which one the picker replaces.
	// svelte-ignore state_referenced_locally
	let replacing = $state(bar.people[0] ?? '');
	// With several people the "With" picker starts empty and offers only people not on it yet.
	// svelte-ignore state_referenced_locally
	let person = $state(bar.people.length > 1 ? '' : (bar.people[0] ?? ''));
	let message = $state('');
	let attempt = $state(0);

	const canDates = $derived(bar.editable);
	const canPerson = $derived(bar.canAssign);
	const options = $derived(replacementOptions(people, bar.people.length > 1 ? bar.people : [], today, person));
	const replaceOptions = $derived(
		bar.people.map((id, i) => ({ value: id, label: names.get(id) ?? `Person ${i + 1}` }))
	);
	const valid = $derived(daysBetween(start, end) >= 0);
	/** "Now …" says the new dates only once they differ: before, the details above already say them. */
	const moved = $derived(start !== bar.start || end !== bar.end);
	/** It opens on its first field, not on the details' "Open the project" link (round 3, 14). */
	const firstField = () =>
		document.getElementById(canPerson ? (bar.people.length > 1 ? 'chg-replace' : 'chg-person') : canDates ? 'chg-start' : '');

	function whole(days: number) {
		start = addDays(start, days);
		end = addDays(end, days);
	}
	function endBy(days: number) {
		end = addDays(end, days);
	}

	function parts(): ChangeParts | null {
		const out: ChangeParts = {};
		if (canDates && (start !== bar.start || end !== bar.end)) out.dates = { start, end };
		if (canPerson) {
			const change = assigneeChange({ people: bar.people, replacing, to: person });
			if (change) out.assignee = change;
		}
		return out.dates || out.assignee ? out : null;
	}

	async function save() {
		message = '';
		const p = parts();
		if (!p) {
			message = 'Nothing changed: the dates and the person are the same.';
			attempt++;
			return;
		}
		if (!valid) {
			message = 'The end cannot be before the start.';
			attempt++;
			return;
		}
		const answer = await flow.submit(bar, p);
		if (answer?.kind === 'refused') {
			message = answer.message;
			attempt++;
			return;
		}
		open = false;
	}

	const steps = [
		{ label: '1 week earlier', days: -7 },
		{ label: '1 day earlier', days: -1 },
		{ label: '1 day later', days: 1 },
		{ label: '1 week later', days: 7 }
	];
</script>

<Dialog bind:open title={`Change: ${bar.name}`} size="lg" initialFocus={canDates || canPerson ? firstField : undefined}>
	<BarDetails {bar} {weekdays} {holidays} {names} named={false} />
	{#if canDates || canPerson}
		<form
			class="form"
			onsubmit={(e) => {
				e.preventDefault();
				void save();
			}}
		>
			<!-- Who first: below the eight nudges it fell under the phone's sticky footer (UI audit 23 Dec, 69). -->
			{#if canPerson}
				<!-- The kit's field labels, as every other dialog (round 3, 14). -->
				{#if bar.people.length > 1}
					<Field label="Replace" id="chg-replace">
						{#snippet children(a)}<Select bind:value={replacing} options={replaceOptions} {...a.kit} />{/snippet}
					</Field>
				{/if}
				<Field label={bar.people.length > 1 ? 'With' : 'Person'} id="chg-person">
					{#snippet children(a)}<Select bind:value={person} {options} placeholder="Choose a person" {...a.kit} />{/snippet}
				</Field>
			{/if}
			{#if canDates}
				<div class="dates">
					<Field label="Start" id="chg-start" width="date">
						{#snippet children(a)}<DatePicker bind:value={start} label="Start date" {...a.kit} />{/snippet}
					</Field>
					<Field label="End" id="chg-end" width="date">
						{#snippet children(a)}<DatePicker bind:value={end} label="End date" {...a.kit} />{/snippet}
					</Field>
				</div>
				<p class="muted now" aria-live="polite">{moved ? `Now ${valid ? formatRange(start, end) : 'the end is before the start'}` : ''}</p>
				<p class="steps-label" aria-hidden="true">Move the whole bar</p>
				<div class="steps" role="group" aria-label="Move the whole bar">
					{#each steps as s (s.days)}
						<button type="button" class="btn quiet" onclick={() => whole(s.days)}>
							<span class="sr-only">Move the whole bar </span>{s.label}
						</button>
					{/each}
				</div>
				<p class="steps-label" aria-hidden="true">Move the end</p>
				<div class="steps" role="group" aria-label="Move the end">
					{#each steps as s (s.days)}
						<button type="button" class="btn quiet" onclick={() => endBy(s.days)}>
							<span class="sr-only">Move the end </span>{s.label}
						</button>
					{/each}
				</div>
			{/if}
			<FormMessage {message} {attempt} />
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
				<button type="submit" class="btn" aria-disabled={flow.saving !== null}>Save</button>
			</div>
		</form>
	{:else}
		<p class="muted">
			{bar.done ? 'Finished work cannot be changed from the schedule.' : 'You can look at this but not change it here.'}
		</p>
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Close</button>
		</div>
	{/if}
</Dialog>

<style>
	.form {
		display: grid;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
	.dates {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-4);
		margin-top: var(--space-2);
	}
	/* Two fields side by side: the kit's space between stacked fields is not wanted here. */
	.dates > :global(.fld + .fld) {
		margin-top: 0;
	}
	.now {
		margin: 0;
	}
	.now:empty {
		display: block;
		height: 0;
	}
	.steps-label {
		margin: var(--space-2) 0 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.steps {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.sr-only {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip: rect(0 0 0 0);
		white-space: nowrap;
	}
</style>
