<script lang="ts">
	/**
	 * The reps and their day (design §9.2, §9.3): target, working days, time zone, which leads
	 * they take, away dates; and, per rep, "Cover…" (another rep works their due people while they
	 * are away) and "Hand over…" (a leaver's whole book to one rep or split across several).
	 */
	import { postJson, sendJson } from '$lib/api/client';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import CoverDialog from './CoverDialog.svelte';
	import { WEEKDAYS, parseCountries, repLine } from './repday';
	import type { RepView } from './types';

	let { reps, onchanged }: { reps: RepView[]; onchanged: () => void | Promise<void> } = $props();

	const mutator = createMutator();
	let message = $state('');
	let attempt = $state(0);

	// Change a rep's day.
	let editing = $state<RepView | null>(null);
	let editOpen = $state(false);
	let target = $state(50);
	let days = $state<number[]>([]);
	let zone = $state('');
	let countries = $state('');
	let away = $state<{ from: string; to: string }[]>([]);
	let awayFrom = $state('');
	let awayTo = $state('');

	function edit(r: RepView) {
		editing = r;
		target = r.day.target;
		days = [...r.day.working_days];
		zone = r.day.time_zone;
		countries = r.takes.countries.join(', ');
		away = r.away.map((a) => ({ ...a }));
		awayFrom = '';
		awayTo = '';
		message = '';
		editOpen = true;
	}

	function addAway() {
		if (!awayFrom || !awayTo || awayTo < awayFrom) return;
		away = [...away, { from: awayFrom, to: awayTo }].sort((a, b) => a.from.localeCompare(b.from));
		awayFrom = '';
		awayTo = '';
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (!editing) return;
		const r = editing;
		const body = {
			day: { target: Number(target), working_days: [...days].sort((a, b) => a - b), time_zone: zone.trim() },
			takes: { ...r.takes, countries: parseCountries(countries) },
			away
		};
		const result = await mutator.run(() => sendJson(fetch, 'PUT', `/api/sales/reps/${r.user_id}/day`, body), {
			done: `${r.name}'s day saved`,
			invalidate: false,
			messages: {
				target_out_of_range: 'The target must be between 1 and 500.',
				working_days_invalid: 'Choose at least one working day.',
				time_zone_invalid: 'Use a time zone such as Asia/Kolkata or Europe/London.',
				away_dates_invalid: 'Each away period must end on or after its first day.'
			},
			onOk: async () => {
				editOpen = false;
				await onchanged();
			}
		});
		message = messageOf(result);
		if (result.status === 'error') attempt++;
	}

	// Cover.
	let covering = $state<RepView | null>(null);
	let coverOpen = $state(false);

	// Hand over.
	let leaving = $state<RepView | null>(null);
	let handOpen = $state(false);
	let handTo = $state<string[]>([]);

	function handOver(r: RepView) {
		leaving = r;
		handTo = [];
		message = '';
		handOpen = true;
	}

	async function confirmHandOver() {
		if (!leaving || handTo.length === 0) return;
		const r = leaving;
		const result = await mutator.run<{ moved: { rep_id: string; people: number }[] }>(
			() => postJson(fetch, `/api/sales/reps/${r.user_id}/hand-over`, { to: handTo }),
			{
				done: (d) => {
					const n = (d?.moved ?? []).reduce((s, m) => s + m.people, 0);
					return `${r.name}'s ${n === 1 ? '1 person' : `${n} people`} handed over`;
				},
				invalidate: false,
				onOk: async () => {
					handOpen = false;
					await onchanged();
				}
			}
		);
		message = messageOf(result);
		if (result.status === 'error') attempt++;
	}
</script>

<FormMessage {message} {attempt} />

<List label="Reps" count={reps.length} testid="rep-table">
	{#snippet empty()}<EmptyState line="Nobody has the Sales rep role yet." />{/snippet}
	{#each reps as r (r.user_id)}
		<ListRow
			name={r.is_lead ? `${r.name} (sales lead)` : r.name}
			detail={repLine(r)}
			date={r.away.length ? `Away ${r.away.length === 1 ? 'once' : `${r.away.length} times`}` : ''}
			menu={[
				{ label: 'Change day…', onselect: () => edit(r) },
				{ label: 'Cover…', onselect: () => { covering = r; coverOpen = true; } },
				{ label: 'Hand over…', onselect: () => handOver(r) }
			]}
			testid="rep-row"
		/>
	{/each}
</List>

<Dialog bind:open={editOpen} title={editing ? `${editing.name}'s day` : 'Rep day'} size="lg">
	<form class="ui-form" onsubmit={save} novalidate>
		<FormMessage {message} {attempt} />
		<Field label="People to call a day" width="date">
			{#snippet children(a)}<input class="input" type="number" min="1" max="500" bind:value={target} {...a.input} data-testid="rep-target" />{/snippet}
		</Field>
		<fieldset class="days">
			<legend>Working days</legend>
			{#each WEEKDAYS as [n, , long] (n)}
				<label class="check">
					<input
						type="checkbox"
						checked={days.includes(n)}
						onchange={(e) => (days = e.currentTarget.checked ? [...days, n] : days.filter((d) => d !== n))}
					/>
					{long}
				</label>
			{/each}
		</fieldset>
		<Field label="Time zone" width="full">
			{#snippet children(a)}<input class="input" type="text" bind:value={zone} placeholder="Asia/Kolkata" {...a.input} />{/snippet}
		</Field>
		<Field label="Only takes leads from these countries (empty takes all)" width="full">
			{#snippet children(a)}<input class="input" type="text" bind:value={countries} placeholder="IN, AE" {...a.input} />{/snippet}
		</Field>
		<fieldset class="away">
			<legend>Away</legend>
			{#if away.length === 0}<p class="none">Not away.</p>{/if}
			<ul class="ranges">
				{#each away as a, i (a.from + a.to)}
					<li>
						{a.from} to {a.to}
						<button type="button" class="btn text small" onclick={() => (away = away.filter((_, j) => j !== i))}>Remove</button>
					</li>
				{/each}
			</ul>
			<div class="add">
				<span class="lbl" aria-hidden="true">From</span>
				<DatePicker bind:value={awayFrom} label="Away from" placeholder="First day" />
				<span class="lbl" aria-hidden="true">To</span>
				<DatePicker bind:value={awayTo} label="Away to" placeholder="Last day" min={awayFrom || undefined} />
				<button type="button" class="btn quiet small" onclick={addAway}>Add</button>
			</div>
		</fieldset>
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (editOpen = false)}>Cancel</button>
			<button type="submit" class="btn primary" data-testid="rep-save">Save</button>
		</div>
	</form>
</Dialog>

{#if covering}
	<CoverDialog bind:open={coverOpen} covered={covering} {reps} onsaved={onchanged} />
{/if}

<Dialog bind:open={handOpen} title={leaving ? `Hand over ${leaving.name}'s people` : 'Hand over'}
	description="Every company and person they own moves now, whole companies only. With several reps the people are split evenly.">
	<FormMessage {message} {attempt} />
	<fieldset class="days">
		<legend>To</legend>
		{#each reps.filter((r) => r.user_id !== leaving?.user_id) as r (r.user_id)}
			<label class="check">
				<input
					type="checkbox"
					checked={handTo.includes(r.user_id)}
					onchange={(e) => (handTo = e.currentTarget.checked ? [...handTo, r.user_id] : handTo.filter((x) => x !== r.user_id))}
				/>
				{r.name}
			</label>
		{/each}
	</fieldset>
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (handOpen = false)}>Cancel</button>
		<button type="button" class="btn danger" aria-disabled={handTo.length === 0 ? 'true' : undefined} onclick={confirmHandOver} data-testid="hand-over-confirm">Hand over</button>
	</div>
</Dialog>

<style>
	.days,
	.away {
		border: 0;
		padding: 0;
		margin: var(--space-4) 0;
	}
	.days legend,
	.away legend {
		font: var(--t-label);
		color: var(--text-2);
		margin-bottom: var(--space-2);
	}
	.check {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		margin-right: var(--space-4);
	}
	.ranges {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.none {
		margin: 0;
		color: var(--text-2);
	}
	.add {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		margin-top: var(--space-2);
	}
	.lbl {
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
