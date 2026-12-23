<script lang="ts">
	/**
	 * Move their leads to… (design §9.3): a leaver's (or an absent rep's) whole book, split evenly
	 * across the people chosen, person by person; it happens now. Each lead goes only to a taker of
	 * its market (22 Dec 2026): a dry run on opening lists every market the leaver holds leads in,
	 * with how many, and each market asks for its own takers (its SDRs, and the sales manager or an
	 * Admin, who may be in either group or both). Each market's leads are split only among the
	 * takers ticked in its group (`by_market`). What each market's leads do is said before the
	 * move, and what stayed after it. It can't be undone (UX review 6.4).
	 */
	import { handOverLines } from '../lead/board';
	import { postJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { marketLabel, type Market } from '../market';
	import { bookText, byMarketBody, groupSplitText, handOverGroups, keptText, nobodyElseText, sameMarket } from './team';
	import type { RepView } from './types';
	import type { components } from '$lib/api/schema';

	type Answer = components['schemas']['BookHandOverResponse'];

	let { open = $bindable(false), leaving, owned = null, reps, onsaved }: {
		open?: boolean;
		leaving: { user_id: string; name: string; market?: RepView['market'] };
		/** Everyone they own and those people's companies, from the board; null when not known. */
		owned?: { people: number; companies: number } | null;
		reps: RepView[];
		onsaved: () => void | Promise<void>;
	} = $props();

	/** The older form (no dry run): one list of takers. */
	let to = $state<string[]>([]);
	/** Each market's own takers. */
	let chosen = $state<Partial<Record<Market, string[]>>>({});
	let message = $state('');
	let attempt = $state(0);
	/** The leaver's book by market (the dry run's answer); null until it answers, or when it cannot
	 *  be read (an older server): then one list of takers of the leaver's market, as before. */
	let book = $state<{ market: Market; people: number }[] | null>(null);
	let reading = $state(false);
	const mutator = createMutator();
	const groups = $derived(book ? handOverGroups(book, reps, leaving.user_id) : []);
	const others = $derived(sameMarket(reps, leaving));
	const lines = $derived(handOverLines(leaving.name, owned, others.filter((r) => to.includes(r.user_id)).map((r) => r.name)));
	const split = $derived(book ? groups.map((g) => groupSplitText(g, chosen[g.market] ?? [], leaving.name)).join(' ') : lines.split);
	const nothing = $derived(book !== null && groups.length === 0);
	const body = $derived(book ? byMarketBody(groups, chosen) : null);
	const anyone = $derived(body ? body.india.length + body.international.length > 0 : to.length > 0);

	let asked = 0;
	$effect(() => {
		if (!open) return;
		to = [];
		chosen = {};
		message = '';
		book = null;
		const mine = ++asked;
		reading = true;
		void postJson(fetch, `/api/sales/reps/${leaving.user_id}/hand-over`, { to: [], dry_run: true })
			.then(async (res) => {
				const d = res.ok ? ((await res.json().catch(() => null)) as Answer | null) : null;
				if (mine === asked && d) book = d.kept ?? [];
			})
			.catch(() => {})
			.finally(() => {
				if (mine === asked) reading = false;
			});
	});

	function pick(id: string, on: boolean) {
		to = on ? [...new Set([...to, id])] : to.filter((x) => x !== id);
	}
	function pickFor(m: Market, id: string, on: boolean) {
		const now = chosen[m] ?? [];
		chosen = { ...chosen, [m]: on ? [...new Set([...now, id])] : now.filter((x) => x !== id) };
	}

	async function confirm() {
		if (!anyone || nothing) return;
		const send = body ? { by_market: body } : { to };
		const result = await mutator.run<Answer>(() => postJson(fetch, `/api/sales/reps/${leaving.user_id}/hand-over`, send), {
			done: (d) => {
				const n = (d?.moved ?? []).reduce((s, m) => s + m.people, 0);
				const moved = `${leaving.name}'s ${n === 1 ? '1 lead' : `${n} leads`} moved`;
				// What stayed: leads of a market nobody chosen works.
				const kept = keptText(d?.kept ?? []);
				return kept ? `${moved}. ${kept}` : moved;
			},
			toastMs: 10_000,
			invalidate: false,
			messages: {
				other_market: 'Hand the leads to SDRs of the same market.',
				not_in_market: 'Each market can only go to its own SDRs, the sales manager or an Admin.',
				no_one_to_take_it: 'Choose who takes the leads.'
			},
			onOk: async () => {
				open = false;
				await onsaved();
			}
		});
		message = messageOf(result);
		if (result.status === 'error') attempt++;
	}
</script>

<Dialog bind:open title="Move {leaving.name}'s leads"
	description="All their leads move now, closed ones too. Each lead goes to someone of its market; with several people the leads are split evenly.">
	<FormMessage {message} {attempt} />
	{#if book}
		<p class="said" data-testid="hand-over-owns">{bookText(leaving.name, groups)}</p>
		{#each groups as g (g.market)}
			<fieldset class="checks to" data-testid="hand-over-market" data-market={g.market}>
				<legend>{marketLabel(g.market)} · {g.people} {g.people === 1 ? 'lead' : 'leads'} to</legend>
				{#if g.takers.length === 0}<p class="said quiet">{nobodyElseText(g.market)} They stay with {leaving.name}.</p>{/if}
				{#each g.takers as r (r.user_id)}
					<label class="check">
						<input type="checkbox" checked={(chosen[g.market] ?? []).includes(r.user_id)} onchange={(e) => pickFor(g.market, r.user_id, e.currentTarget.checked)} />
						{r.name}
					</label>
				{/each}
			</fieldset>
		{/each}
	{:else if reading}
		<p class="said quiet" role="status">Reading {leaving.name}'s leads…</p>
	{:else}
		{#if lines.owns}<p class="said" data-testid="hand-over-owns">{lines.owns}</p>{/if}
		{#if others.length === 0}<p class="said" data-testid="hand-over-nobody">{nobodyElseText(leaving.market)}</p>{/if}
		<fieldset class="checks to">
			<legend>To</legend>
			{#each others as r (r.user_id)}
				<label class="check">
					<input type="checkbox" checked={to.includes(r.user_id)} onchange={(e) => pick(r.user_id, e.currentTarget.checked)} />
					{r.name}
				</label>
			{/each}
		</fieldset>
	{/if}
	{#if split && anyone}<p class="said" aria-live="polite" data-testid="hand-over-split">{split}</p>{/if}
	<p class="said quiet">This can't be undone. To move a lead back later, change its Rep on Leads.</p>
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
		<button type="button" class="btn danger" aria-disabled={!anyone || nothing ? 'true' : undefined} onclick={confirm} data-testid="hand-over-confirm">Move their leads</button>
	</div>
</Dialog>

<style>
	.said {
		margin: var(--space-3) 0 0;
	}
	.said.quiet {
		color: var(--text-2);
	}
	.to {
		margin: var(--space-4) 0;
	}
	.to legend {
		font: var(--t-label);
		color: var(--text-2);
		margin-bottom: var(--space-2);
	}
</style>
