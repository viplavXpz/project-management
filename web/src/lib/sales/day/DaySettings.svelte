<script lang="ts">
	/**
	 * Sales settings, the day (lane B, design §9.1–9.3 and §9.6): the retry rule and working
	 * hours, each rep's target, days, time zone, what leads they take and when they are away,
	 * cover for leave and hand-over. With `users.manage` (Admin) also the sales team: who holds
	 * Sales rep or Sales lead.
	 */
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import RepTable from './RepTable.svelte';
	import SalesTeam from './SalesTeam.svelte';
	import type { CoverView, DaySettings, RepView } from './types';

	const me = $derived(page.data.me);
	const canSettings = $derived(!!me?.sales_caps?.includes('sales.settings'));
	const canTeam = $derived(!!me?.studio_caps?.includes('users.manage') && !me?.preview_of);

	let loaded = $state(false);
	let maxTries = $state(5);
	let gap = $state(2);
	let alternate = $state(true);
	let start = $state('09:00');
	let end = $state('18:00');
	let reps = $state<RepView[]>([]);
	let covers = $state<CoverView[]>([]);
	let message = $state('');
	let attempt = $state(0);
	const mutator = createMutator();

	async function getJson<T>(path: string): Promise<T | null> {
		const res = await api(fetch, path);
		return res.ok ? ((await res.json()) as T) : null;
	}

	async function load() {
		const [s, r, c] = await Promise.all([
			getJson<DaySettings>('/api/sales/settings/day'),
			getJson<{ reps: RepView[] }>('/api/sales/reps'),
			getJson<{ covers: CoverView[] }>('/api/sales/cover')
		]);
		if (s) {
			maxTries = s.retry.max_tries;
			gap = s.retry.gap_working_days;
			alternate = s.retry.alternate_half_day;
			start = s.hours.start.slice(0, 5);
			end = s.hours.end.slice(0, 5);
		}
		reps = r?.reps ?? [];
		covers = c?.covers ?? [];
		loaded = true;
	}

	$effect(() => {
		if (browser && canSettings) void load();
	});

	async function saveDay(event: SubmitEvent) {
		event.preventDefault();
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
	}

	async function endCover(c: CoverView) {
		const result = await mutator.run(() => sendJson(fetch, 'DELETE', `/api/sales/cover/${c.id}`), {
			done: `Cover for ${c.covered_name} ended`,
			invalidate: false,
			onOk: load
		});
		message = messageOf(result);
		if (result.status === 'error') attempt++;
	}

	const day = (d: string) => new Date(`${d}T00:00:00`).toLocaleDateString('en-GB', { weekday: 'short', day: 'numeric', month: 'short' });
</script>

{#if canSettings}
	<section class="day" aria-labelledby="day-settings" data-testid="day-settings">
		<h2 id="day-settings" class="title">The day</h2>
		<FormMessage {message} {attempt} />

		<form class="ui-form rule" onsubmit={saveDay} novalidate aria-label="Retry rule and working hours">
			<Field label="Tries per rep" hint="When they run out, the lead goes to another rep once, then waits in Parked." width="date">
				{#snippet children(a)}<input class="input" type="number" min="1" max="10" bind:value={maxTries} {...a.input} data-testid="day-max-tries" />{/snippet}
			</Field>
			<Field label="Working days between tries" width="date">
				{#snippet children(a)}<input class="input" type="number" min="1" max="10" bind:value={gap} {...a.input} />{/snippet}
			</Field>
			<label class="check">
				<input type="checkbox" bind:checked={alternate} />
				Alternate morning and afternoon
			</label>
			<Field label="Working hours start (each person's own time)" width="date">
				{#snippet children(a)}<input class="input" type="time" bind:value={start} {...a.input} />{/snippet}
			</Field>
			<Field label="Working hours end" width="date">
				{#snippet children(a)}<input class="input" type="time" bind:value={end} {...a.input} />{/snippet}
			</Field>
			<button type="submit" class="btn quiet" data-testid="day-save">Save day settings</button>
		</form>

		{#if loaded}
			<RepTable {reps} onchanged={load} />

			<List label="Cover for leave" count={covers.length} testid="day-covers">
				{#snippet empty()}<EmptyState line="Nobody is covering for anyone." />{/snippet}
				{#each covers as c (c.id)}
					<ListRow
						name="{c.covering_name} covers {c.covered_name}"
						detail={c.active ? 'Running now' : 'Not started yet'}
						date="{day(c.from_on)} to {day(c.to_on)}"
						action={{ label: 'End cover', onclick: () => endCover(c) }}
						testid="cover-row"
					/>
				{/each}
			</List>
		{/if}
	</section>
{/if}

{#if canTeam}
	<SalesTeam />
{/if}

<style>
	.day {
		margin-top: var(--space-8, 2.5rem);
	}
	.title {
		margin: 0 0 var(--space-4);
		font: var(--t-head);
	}
	.rule {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: var(--space-3) var(--space-4);
		margin-bottom: var(--space-6);
	}
	.rule :global(.fld + .fld) {
		margin-top: 0;
	}
	.check {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
	}
</style>
