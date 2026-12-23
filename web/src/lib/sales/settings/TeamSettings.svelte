<script lang="ts">
	/**
	 * Settings > Team: everything set per person, on one page (UX review 7.7). Everyone on the
	 * studio side with their one role; each Admin has a "Takes leads" switch (off by default: on,
	 * they appear among the reps, get a Today list and can be given leads); each rep's day (calls a
	 * day, working days, time zone, countries, away) from their row's menu; who closes deals after
	 * a meeting. Roles are changed in Settings > People, never here.
	 *
	 * A list page (ruling 1.2): every change here saves at once, a switch on its flip, a dialog on
	 * its Save, and a toast says so (the switch's toast has Undo).
	 */
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Select from '$lib/ui/Select.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import RepTable from '../day/RepTable.svelte';
	import { repLine } from '../day/repday';
	import type { RepView, TeamMember } from '../day/types';
	import { NOBODY, closerBody, closerOptions } from '../followups';
	import { marketLabel } from '../market';
	import { closerLine, refusedLine, roleLine, splitTeam, takesLine } from './team-settings';

	interface FollowUps {
		later_today_hours: number;
		whatsapp_template: string;
		closer_id: string | null;
		international_closer_id?: string | null;
	}

	let people = $state<TeamMember[]>([]);
	let reps = $state<RepView[]>([]);
	let loaded = $state(false);
	let message = $state('');
	let attempt = $state(0);
	let busy = $state('');
	/** A "Takes leads" change the server refused, said on that person's row (1.3). */
	let refused = $state<{ id: string; text: string } | null>(null);
	let followUps = $state<FollowUps | null>(null);
	const mutator = createMutator();
	const split = $derived(splitTeam(people));
	const canPeople = $derived(!!page.data.me?.studio_caps?.includes('users.manage'));
	const canTeam = $derived(!!page.data.me?.sales_caps?.includes('sales.see_all'));
	const nameOf = (id: string | null | undefined) => (id ? (people.find((p) => p.user_id === id)?.name ?? 'someone in sales') : null);
	let repTable = $state<{ edit: (r: RepView) => void }>();

	async function loadPeople() {
		const res = await api(fetch, '/api/sales/reps/team');
		people = res.ok ? ((await res.json()) as { people: TeamMember[] }).people : people;
	}

	async function loadReps() {
		const res = await api(fetch, '/api/sales/reps');
		reps = res.ok ? ((await res.json()) as { reps: RepView[] }).reps : reps;
	}

	async function load() {
		await Promise.all([loadPeople(), loadReps()]);
		loaded = true;
		try {
			const f = await api(fetch, '/api/sales/settings/follow-ups');
			if (f.ok) followUps = (await f.json()) as FollowUps;
		} catch {
			/* the closer line is left out */
		}
	}

	$effect(() => {
		if (browser) void load();
	});

	const repOf = (id: string) => reps.find((r) => r.user_id === id);

	async function setTakes(p: TeamMember, on: boolean, input: HTMLInputElement) {
		message = '';
		refused = null;
		busy = p.user_id;
		const result = await mutator.run<{ on: boolean }>(
			() => sendJson(fetch, 'PUT', `/api/sales/team/${p.user_id}/takes-leads`, { on }),
			{
				done: on ? `${p.name} takes leads now` : `${p.name} no longer takes leads`,
				invalidate: false,
				undo: async () => {
					const res = await sendJson(fetch, 'PUT', `/api/sales/team/${p.user_id}/takes-leads`, { on: !on });
					await Promise.all([loadPeople(), loadReps()]);
					return res;
				},
				onOk: async (data) => {
					p.takes_leads = data?.on ?? on;
					await loadReps();
				}
			}
		);
		busy = '';
		if (result.status === 'error') {
			// The value on the page did not change, so a redraw would not reset the switch: put it
			// back by hand to what the server holds (1.3).
			input.checked = !on;
			if (result.code === 'move_leads_first') refused = { id: p.user_id, text: refusedLine(p.name, await openLeadsOf(p.user_id)) };
			else {
				message = messageOf(result);
				attempt++;
			}
			await loadPeople();
		}
	}

	/** How many open leads someone owns, from the team board (null when it cannot be read). */
	async function openLeadsOf(id: string): Promise<number | null> {
		if (!canTeam) return null;
		try {
			const res = await api(fetch, '/api/sales/board');
			if (!res.ok) return null;
			const b = (await res.json()) as { reps: { rep_id: string; open_leads?: number }[] };
			return b.reps.find((r) => r.rep_id === id)?.open_leads ?? null;
		} catch {
			return null;
		}
	}

	function menuFor(p: TeamMember): MenuEntry[] {
		const out: MenuEntry[] = [];
		const rep = repOf(p.user_id);
		if (rep) out.push({ label: 'Change their day…', onselect: () => repTable?.edit(rep) });
		if (canTeam && rep) out.push({ label: 'Move their leads to…', href: `/sales/team?move=${p.user_id}` });
		if (canPeople) out.push({ label: 'Change role', href: '/settings/people' });
		return out;
	}

	// Who closes deals after a meeting: its own small dialog, saved at once.
	let closerOpen = $state(false);
	let closerChoice = $state(NOBODY);
	let abroadCloserChoice = $state(NOBODY);
	let closerMessage = $state('');
	function openCloser() {
		closerChoice = followUps?.closer_id ?? NOBODY;
		abroadCloserChoice = followUps?.international_closer_id ?? NOBODY;
		closerMessage = '';
		closerOpen = true;
	}
	async function saveCloser(e: SubmitEvent) {
		e.preventDefault();
		if (!followUps) return;
		const body = {
			...followUps,
			closer_id: closerBody(closerChoice),
			international_closer_id: closerBody(abroadCloserChoice)
		};
		const result = await mutator.run<FollowUps>(() => sendJson(fetch, 'PUT', '/api/sales/settings/follow-ups', body), {
			done: 'Closer saved',
			invalidate: false,
			messages: { closer_not_in_sales: 'Choose someone who works in sales.' },
			onOk: (data) => {
				followUps = data ?? body;
				closerOpen = false;
			}
		});
		closerMessage = messageOf(result);
	}
</script>

<section aria-label="Team" data-testid="team-settings">
	<p class="help">
		An Admin can take leads too: switch it on and they appear among the reps, get a Today list and can be given leads.
		Roles are changed in
		{#if canPeople}<a href="/settings/people">Settings &gt; Staff</a>{:else}Settings &gt; Staff{/if}.
	</p>
	{#if followUps}
		<p class="help closer" data-testid="team-closer">
			<span>{closerLine(nameOf(followUps.closer_id), nameOf(followUps.international_closer_id))}</span>
			<button type="button" class="btn quiet small" onclick={openCloser} data-testid="team-closer-change">Change…</button>
		</p>
	{/if}
	<FormMessage {message} {attempt} />
	{#if loaded}
		{#snippet rows(group: TeamMember[])}
			{#each group as p (p.user_id)}
				{@const rep = repOf(p.user_id)}
				{#snippet detail()}
					<span class="detail">
						<span>{roleLine(p)}{p.email ? ` · ${p.email}` : ''}</span>
						{#if rep}<span class="day" data-testid="team-day">{rep.market ? `${marketLabel(rep.market)} · ` : ''}{repLine(rep)}{rep.away.length ? ` · away ${rep.away.length === 1 ? 'once' : `${rep.away.length} times`}` : ''}</span>{/if}
						{#if rep && !rep.is_lead && !rep.market}<span class="no-market" data-testid="no-market">No market: no hand-out</span>{/if}
						{#if refused?.id === p.user_id}
							<span class="refused" role="alert" data-testid="takes-leads-refused">
								{refused.text}
								{#if canTeam}<a class="btn quiet small" href="/sales/team?move={p.user_id}">Move their leads…</a>{/if}
							</span>
						{/if}
					</span>
				{/snippet}
				<ListRow name={p.name} {detail} menu={menuFor(p)} statusWidth="10rem" testid="team-row">
					{#snippet status()}
						{#if p.takes_leads !== undefined && p.takes_leads !== null}
							<label class="check">
								<input
									type="checkbox"
									class="switch"
									role="switch"
									checked={p.takes_leads}
									disabled={busy === p.user_id}
									onchange={(e) => setTakes(p, e.currentTarget.checked, e.currentTarget)}
									data-testid="takes-leads"
								/>
								Takes leads
							</label>
						{:else if takesLine(p)}
							<span class="by-role">{takesLine(p)}</span>
						{/if}
					{/snippet}
				</ListRow>
			{/each}
		{/snippet}
		<List label="Sales team" count={split.sales.length} testid="team-settings-list">
			{#snippet empty()}<EmptyState line="Nobody has a sales role yet. Give someone the Sales rep role in Settings > Staff." />{/snippet}
			{@render rows(split.sales)}
		</List>
		{#if split.others.length > 0}
			<List label="Others in the studio" count={split.others.length} foldable folded testid="team-others-list">
				{@render rows(split.others)}
			</List>
		{/if}
		<RepTable bind:this={repTable} {reps} showList={false} onchanged={loadReps} />
	{/if}
</section>

<Dialog bind:open={closerOpen} title="Who closes deals after a meeting">
	<form class="ui-form" onsubmit={saveCloser} novalidate>
		<FormMessage message={closerMessage} />
		<Select bind:value={closerChoice} label="Closer for India" options={closerOptions(reps)} testid="follow-up-closer" />
		<Select bind:value={abroadCloserChoice} label="Closer for International" options={closerOptions(reps)} testid="follow-up-closer-international" />
		<p class="help">At “Discovery call done”, the lead and their company go to the closer of the lead's market. One person may be both. Who booked the meeting stays on the lead and keeps the credit. A change applies from the next time a lead reaches “Discovery call done”.</p>
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (closerOpen = false)}>Cancel</button>
			<button type="submit" class="btn primary" data-testid="closer-save">Save</button>
		</div>
	</form>
</Dialog>

<style>
	.by-role {
		color: var(--text-2);
	}
	.help {
		margin: 0 0 var(--space-4);
		color: var(--text-2);
	}
	.closer {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		color: var(--text);
	}
	.detail {
		display: grid;
		gap: 2px;
		min-width: 0;
	}
	.day {
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.no-market {
		color: var(--warning);
		white-space: normal;
	}
	.refused {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-top: var(--space-1);
		color: var(--danger);
		white-space: normal;
	}
</style>
