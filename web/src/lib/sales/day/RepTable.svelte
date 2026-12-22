<script lang="ts">
	/**
	 * The reps and their day (design §9.2, §9.3): target, working days, time zone, which leads
	 * they take, away dates. Cover for leave and moving a rep's leads are on the Team page.
	 * Settings > Team draws the people itself and only uses the dialog (`showList={false}`, then
	 * `edit(rep)`), so every per-person setting sits on one page (UX review 7.7). The dialog's
	 * Save saves that rep's day at once (ruling 1.2: a list page).
	 */
	import { api, sendJson } from '$lib/api/client';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { countriesFor, marketOptions, type Market } from '../market';
	import { countryNameOf } from '../people/local-time';
	import Combobox from '$lib/ui/Combobox.svelte';
	import {
		DAY_MESSAGES,
		WEEKDAYS,
		countryChoices,
		daySavedText,
		droppedText,
		keepCountries,
		listsInMarket,
		marketChoice,
		marketProblem,
		repLine,
		type MarketChoice
	} from './repday';
	import type { RepView } from './types';
	import type { components } from '$lib/api/schema';

	let { reps, onchanged, showList = true }: { reps: RepView[]; onchanged: () => void | Promise<void>; showList?: boolean } = $props();

	const mutator = createMutator();
	let message = $state('');
	let attempt = $state(0);

	// Change a rep's day.
	let editing = $state<RepView | null>(null);
	let editOpen = $state(false);
	let target = $state(50);
	let days = $state<number[]>([]);
	let zone = $state('');
	let countries = $state<string[]>([]);
	let market = $state<MarketChoice>('');
	const countryList = $derived(
		countriesFor(market === 'none' || market === '' ? null : market, countryChoices(editing?.takes.countries ?? []))
	);
	let away = $state<{ from: string; to: string }[]>([]);
	let awayFrom = $state('');
	let awayTo = $state('');

	/** Lead preferences outside the market, taken out: said under the countries (review, 23 Dec:
	 *  a country the picker no longer offers could neither be seen nor removed, and the day
	 *  could not be saved). */
	let droppedCountries = $state<string[]>([]);
	let droppedLists = $state<string[]>([]);
	const dropped = $derived(droppedText([...droppedCountries, ...droppedLists], market));

	export function edit(r: RepView) {
		editing = r;
		target = r.day.target;
		days = [...r.day.working_days];
		zone = r.day.time_zone;
		market = marketChoice(r);
		countries = [...r.takes.countries];
		away = r.away.map((a) => ({ ...a }));
		awayFrom = '';
		awayTo = '';
		message = '';
		droppedCountries = [];
		droppedLists = [];
		held = new Set();
		fitMarket(r.takes.countries);
		editOpen = true;
	}

	function chooseMarket(m: MarketChoice) {
		market = m;
		fitMarket(countries);
	}

	/** Every country the dialog has held since it opened: what a market leaves out is said. */
	let held = new Set<string>();
	let listsAsked = 0;

	/** Lead preferences narrow only within the market: what does not fit is taken out, and said. */
	function fitMarket(from: string[]) {
		for (const c of from) held.add(c);
		countries = keepCountries(market, from);
		droppedCountries = [...held].filter((c) => keepCountries(market, [c]).length === 0).map((c) => countryNameOf(c) || c);
		const r = editing;
		if (!r) return;
		const mine = ++listsAsked;
		void listsIn(r.takes.list_ids).then((l) => {
			if (mine === listsAsked) droppedLists = l.dropped;
		});
	}

	/** The lists in Lead preferences that are in the market; as they are when they cannot be read. */
	async function listsIn(ids: string[]): Promise<{ kept: string[]; dropped: string[] }> {
		const choice = market;
		if (ids.length === 0 || (choice !== 'india' && choice !== 'international')) return { kept: ids, dropped: [] };
		try {
			const res = await api(fetch, '/api/sales/lists');
			if (!res.ok) return { kept: ids, dropped: [] };
			const lists = ((await res.json()) as { items: { id: string; name?: string | null; market?: Market | null }[] }).items;
			return listsInMarket(choice, ids, lists);
		} catch {
			return { kept: ids, dropped: [] };
		}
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
		const problem = marketProblem(market, r.is_lead);
		if (problem) {
			message = problem;
			attempt++;
			return;
		}
		const body = {
			market: market === 'none' ? null : market,
			day: { target: Number(target), working_days: [...days].sort((a, b) => a - b), time_zone: zone.trim() },
			// Every save, not only a change of market: a day saved before markets may hold a country
			// or list of the other one, and the server refuses it.
			takes: {
				...r.takes,
				countries: keepCountries(market, countries),
				list_ids: (await listsIn(r.takes.list_ids)).kept
			},
			away
		};
		type Saved = components['schemas']['RepDaySaved'];
		const result = await mutator.run<Saved>(() => sendJson(fetch, 'PUT', `/api/sales/reps/${r.user_id}/day`, body), {
			done: (d) => daySavedText(r.name, r.market, d?.returned_to_pool ?? 0),
			invalidate: false,
			messages: DAY_MESSAGES,
			onOk: async () => {
				editOpen = false;
				await onchanged();
			}
		});
		message = messageOf(result);
		if (result.status === 'error') attempt++;
	}
</script>

{#if showList}
<FormMessage {message} {attempt} />

<List label="Reps" count={reps.length} testid="rep-table">
	{#snippet empty()}<EmptyState line="Nobody has the Sales rep role yet." />{/snippet}
	{#each reps as r (r.user_id)}
		<ListRow
			name={r.name}
			detail={repLine(r)}
			date={r.away.length ? `Away ${r.away.length === 1 ? 'once' : `${r.away.length} times`}` : ''}
			menu={[
				{ label: 'Change day…', onselect: () => edit(r) }
			]}
			testid="rep-row"
		/>
	{/each}
</List>
{/if}

<Dialog bind:open={editOpen} title={editing ? `${editing.name}'s day` : 'Rep day'} size="lg">
	<form class="ui-form" onsubmit={save} novalidate>
		<FormMessage {message} {attempt} />
		<fieldset class="days checks">
			<legend>Market</legend>
			{#each marketOptions() as o (o.value)}
				<label class="check">
					<input type="radio" name="rep-market" checked={market === o.value} onchange={() => chooseMarket(o.value)} />
					{o.label}
				</label>
			{/each}
			{#if editing?.is_lead}
				<label class="check">
					<input type="radio" name="rep-market" checked={market === 'none'} onchange={() => chooseMarket('none')} />
					None: no hand-out
				</label>
			{/if}
		</fieldset>
		<Field label="Leads to call a day" width="date">
			{#snippet children(a)}<input class="input" type="number" min="1" max="500" bind:value={target} {...a.input} data-testid="rep-target" />{/snippet}
		</Field>
		<fieldset class="days checks">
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
		<Field
			label="Only takes leads from these countries"
			hint="Leave empty to take leads from every country. With a list, leads with no country are left out."
			width="full"
		>
			{#snippet children(a)}<Combobox
					multiple
					bind:values={countries}
					options={countryList}
					id={a.kit.id}
					describedBy={a.kit.describedBy}
					placeholder="Type a country or code…"
				/>{/snippet}
		</Field>
		{#if dropped}<p class="dropped" role="status" data-testid="prefs-dropped">{dropped}. Save to keep it so.</p>{/if}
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
	.ranges {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.none {
		margin: 0;
		color: var(--text-2);
	}
	.dropped {
		margin: calc(-1 * var(--space-2)) 0 var(--space-3);
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-strong);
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
