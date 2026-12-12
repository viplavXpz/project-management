<script lang="ts">
	/**
	 * Sales settings, the day (lane B, design §9.1–9.3): the retry rule and working hours, each
	 * rep's target, days, time zone, what leads they take and when they are away. Cover for leave
	 * and hand-over are on the Team page; roles are changed in Settings > People.
	 */
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { timeOptions } from '$lib/admin/hours';
	import { isDirty, snapshot } from '../settings/dirty';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import RepTable from './RepTable.svelte';
	import type { DaySettings, RepView } from './types';

	const me = $derived(page.data.me);
	const canSettings = $derived(!!me?.sales_caps?.includes('sales.settings'));

	let loaded = $state(false);
	let maxTries = $state(5);
	let gap = $state(2);
	let alternate = $state(true);
	let start = $state('09:00');
	let end = $state('18:00');
	let reps = $state<RepView[]>([]);
	let baseline = $state<string | null>(null);
	let message = $state('');
	let attempt = $state(0);
	const mutator = createMutator();

	async function getJson<T>(path: string): Promise<T | null> {
		const res = await api(fetch, path);
		return res.ok ? ((await res.json()) as T) : null;
	}

	async function load() {
		const [s, r] = await Promise.all([
			getJson<DaySettings>('/api/sales/settings/day'),
			getJson<{ reps: RepView[] }>('/api/sales/reps')
		]);
		if (s) {
			maxTries = s.retry.max_tries;
			gap = s.retry.gap_working_days;
			alternate = s.retry.alternate_half_day;
			start = s.hours.start.slice(0, 5);
			end = s.hours.end.slice(0, 5);
			baseline = snapshot(values());
		}
		reps = r?.reps ?? [];
		loaded = true;
	}

	/** A change to a rep's row reloads the reps only: unsaved retry and hours edits stay. */
	async function loadReps() {
		reps = (await getJson<{ reps: RepView[] }>('/api/sales/reps'))?.reps ?? reps;
	}

	$effect(() => {
		if (browser && canSettings) void load();
	});

	const values = () => [Number(maxTries), Number(gap), alternate, start, end];
	/** Whether the day form differs from what is saved (the page's one Save asks). */
	export const changed = () => isDirty(values(), baseline);

	/** Saves the day form; true when saved. The page's one Save calls it. */
	export async function save(): Promise<boolean> {
		message = '';
		const body = {
			retry: { max_tries: Number(maxTries), gap_working_days: Number(gap), alternate_half_day: alternate },
			hours: { start: `${start}:00`, end: `${end}:00` }
		};
		const result = await mutator.run(() => sendJson(fetch, 'PUT', '/api/sales/settings/day', body), {
			done: 'Day settings saved',
			invalidate: false,
			messages: {
				max_tries_out_of_range: 'Tries must be between 1 and 10.',
				gap_out_of_range: 'The gap must be between 1 and 10 working days.',
				hours_invalid: 'The day must end after it starts.'
			}
		});
		message = messageOf(result);
		if (result.status === 'error') attempt++;
		else baseline = snapshot(values());
		return result.status !== 'error';
	}
</script>

{#if canSettings}
	<section class="day" aria-label="The day" data-testid="day-settings">
		<FormMessage {message} {attempt} />

		<form class="ui-form rule" onsubmit={(e) => { e.preventDefault(); void save(); }} novalidate aria-label="Retry rule and working hours">
			<Field label="Tries per rep" hint="When they run out, the lead goes to another rep once, then waits in Parked." width="date">
				{#snippet children(a)}<input class="input" type="number" min="1" max="10" bind:value={maxTries} {...a.input} data-testid="day-max-tries" />{/snippet}
			</Field>
			<Field label="Working days between tries" width="date">
				{#snippet children(a)}<input class="input" type="number" min="1" max="10" bind:value={gap} {...a.input} />{/snippet}
			</Field>
			<label class="check">
				<input type="checkbox" class="switch" role="switch" bind:checked={alternate} />
				Alternate morning and afternoon
			</label>
			<div class="hours">
				<Field label="Working hours start" width="date">
					{#snippet children(a)}<Select bind:value={start} options={timeOptions([start])} {...a.kit} testid="day-start" />{/snippet}
				</Field>
				<Field label="Working hours end" width="date">
					{#snippet children(a)}<Select bind:value={end} options={timeOptions([end])} {...a.kit} testid="day-end" />{/snippet}
				</Field>
			</div>
			<p class="hours-note">The hours are each person's own time.</p>
		</form>

		{#if loaded}
			<RepTable {reps} onchanged={loadReps} />
		{/if}
	</section>
{/if}

<style>
	/* One field under the other (the form's own column); a field beside another only where the two
	   are a pair. */
	.rule {
		margin-bottom: var(--space-6);
	}
	.rule :global(.fld + .fld) {
		margin-top: 0;
	}
	/* The switch's label is as wide as its words, not the form (a click beside it does nothing). */
	.rule :global(.check) {
		justify-self: start;
	}
	.hours-note {
		margin: calc(var(--space-2) * -1) 0 0;
		color: var(--text-2);
		font: var(--t-label);
		font-weight: 400;
	}
	.hours {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: var(--space-3) var(--space-4);
	}
	.hours :global(.fld) {
		flex: 0 0 200px;
	}
	/* On a phone the two hours are as wide as the form, one under the other (not two half boxes). */
	@media (max-width: 767px) {
		.hours :global(.fld) {
			flex: 1 1 100%;
			max-width: none;
		}
	}
</style>
