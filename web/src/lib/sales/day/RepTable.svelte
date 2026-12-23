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
		outsideText,
		keepCountries,
		listsInMarket,
		marketChoice,
		marketProblem,
		repLine,
		switchMarket,
		takenOutText,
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
	const marketOf = (m: MarketChoice) => (m === 'india' || m === 'international' ? m : null);
	/** The countries the picker offers: the market's, and any saved one outside it, still chosen,
	 *  so it can be seen and removed (the server keeps a saved one; it refuses only a new one). */
	const countryList = $derived.by(() => {
		const all = countryChoices(editing?.takes.countries ?? []);
		const inMarket = countriesFor(marketOf(market), all);
		const kept = all.filter((c) => countries.includes(c.value) && !inMarket.includes(c));
		return [...inMarket, ...kept];
	});
	let away = $state<{ from: string; to: string }[]>([]);
	let awayFrom = $state('');
	let awayTo = $state('');

	/** Lead preferences outside the market (review, 23 Dec). The market unchanged: those saved
	 *  before are kept as they were, and said, so the manager decides. A change of market: those
	 *  of the old market are taken out (countries unticked, lists dropped), and said. */
	let outsideLists = $state<string[]>([]);
	let listIds = $state<string[]>([]);
	let removedCountries = $state<string[]>([]);
	const changed = $derived(!!editing && marketOf(market) !== null && marketOf(market) !== (editing.market ?? null));
	const outsideCountries = $derived(
		(editing?.takes.countries ?? []).filter((c) => countries.includes(c) && keepCountries(market, [c]).length === 0).map((c) => countryNameOf(c) || c)
	);
	const outside = $derived(
		changed
			? takenOutText([...removedCountries.map((c) => countryNameOf(c) || c), ...outsideLists], market)
			: outsideText(outsideCountries, outsideLists, market)
	);
	let listsAsked = 0;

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
		outsideLists = [];
		listIds = [...r.takes.list_ids];
		removedCountries = [];
		readLists();
		editOpen = true;
	}

	function chooseMarket(m: MarketChoice) {
		market = m;
		const r = editing;
		if (r) {
			const next = switchMarket(r.market, m, r.takes.countries, countries);
			countries = next.countries;
			removedCountries = next.removed;
		}
		readLists();
	}

	/** The names of the saved lists outside the chosen market. */
	function readLists() {
		const r = editing;
		const choice = market;
		const mine = ++listsAsked;
		if (!r || r.takes.list_ids.length === 0 || !marketOf(choice)) {
			outsideLists = [];
			listIds = r ? [...r.takes.list_ids] : [];
			return;
		}
		void api(fetch, '/api/sales/lists')
			.then(async (res) => {
				if (!res.ok) return;
				const lists = ((await res.json()) as { items: { id: string; name?: string | null; market?: Market | null }[] }).items;
				if (mine !== listsAsked) return;
				const split = listsInMarket(choice, r.takes.list_ids, lists);
				outsideLists = split.dropped;
				// A change of market drops the old market's lists; the same market keeps them.
				listIds = marketOf(choice) !== (r.market ?? null) ? split.kept : [...r.takes.list_ids];
			})
			.catch(() => {});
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
			// The same market: saved Lead preferences outside it go back as they were (the server
			// keeps them; the picker offers no new one). A change of market: the old market's are
			// left out (the server takes them out too).
			takes: { ...r.takes, countries: [...countries], list_ids: [...listIds] },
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
		{#if outside}<p class="dropped" role="status" data-testid="prefs-outside">{outside}</p>{/if}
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
