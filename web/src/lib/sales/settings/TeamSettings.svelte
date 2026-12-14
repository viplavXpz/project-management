<script lang="ts">
	/**
	 * Settings > Team: everyone on the studio side with their one role. Each Admin has a "Takes
	 * leads" switch (off by default: on, they appear among the reps, get a Today list and can be
	 * given leads). Roles are changed in Settings > People, never here.
	 */
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import type { TeamMember } from '../day/types';
	import { closerLine, roleLine, splitTeam, takesLeadsError, takesLine } from './team-settings';

	let people = $state<TeamMember[]>([]);
	let loaded = $state(false);
	let message = $state('');
	let attempt = $state(0);
	let busy = $state('');
	let closer = $state<string | null | undefined>(undefined);
	const mutator = createMutator();
	const split = $derived(splitTeam(people));
	const canPeople = $derived(!!page.data.me?.studio_caps?.includes('users.manage'));

	async function load() {
		const res = await api(fetch, '/api/sales/reps/team');
		people = res.ok ? ((await res.json()) as { people: TeamMember[] }).people : [];
		loaded = true;
		try {
			const f = await api(fetch, '/api/sales/settings/follow-ups');
			if (f.ok) {
				const id = ((await f.json()) as { closer_id: string | null }).closer_id;
				closer = id ? (people.find((p) => p.user_id === id)?.name ?? 'someone in sales') : null;
			}
		} catch {
			/* the line is left out */
		}
	}

	$effect(() => {
		if (browser) void load();
	});

	async function setTakes(p: TeamMember, on: boolean) {
		message = '';
		busy = p.user_id;
		const result = await mutator.run<{ on: boolean }>(
			() => sendJson(fetch, 'PUT', `/api/sales/team/${p.user_id}/takes-leads`, { on }),
			{
				done: on ? `${p.name} takes leads now` : `${p.name} no longer takes leads`,
				invalidate: false,
				messages: { move_leads_first: takesLeadsError('move_leads_first') },
				onOk: (data) => {
					p.takes_leads = data?.on ?? on;
				}
			}
		);
		busy = '';
		if (result.status === 'error') {
			message = messageOf(result);
			attempt++;
			await load(); // draw the switch as the server holds it
		}
	}
</script>

<section aria-label="Team" data-testid="team-settings">
	<p class="help">
		Reps and the sales lead take leads by their role. An Admin can take leads too: switch it on and they appear among the reps, get a Today list and can be given leads.
		The switch saves at once and changes who is given leads. Roles are changed in
		{#if canPeople}<a href="/settings/people">Settings &gt; People</a>{:else}Settings &gt; People{/if}.
	</p>
	{#if closer !== undefined}
		<p class="help" data-testid="team-closer">{closerLine(closer)} Change it under <a href="/settings/sales/day">The day</a>.</p>
	{/if}
	<FormMessage {message} {attempt} />
	{#if loaded}
		{#snippet rows(group: TeamMember[])}
			{#each group as p (p.user_id)}
				<ListRow
					name={p.name}
					detail={`${roleLine(p)}${p.email ? ` · ${p.email}` : ''}`}
					action={canPeople ? { label: 'Change role', name: `Change role for ${p.name}`, href: '/settings/people' } : undefined}
					testid="team-row"
				>
					{#snippet status()}
						{#if p.takes_leads !== undefined && p.takes_leads !== null}
							<label class="check">
								<input
									type="checkbox"
									class="switch"
									role="switch"
									checked={p.takes_leads}
									disabled={busy === p.user_id}
									onchange={(e) => setTakes(p, e.currentTarget.checked)}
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
			{#snippet empty()}<EmptyState line="Nobody has a sales role yet. Give someone the Sales rep role in Settings > People." />{/snippet}
			{@render rows(split.sales)}
		</List>
		{#if split.others.length > 0}
			<List label="Others in the studio" count={split.others.length} foldable folded testid="team-others-list">
				{@render rows(split.others)}
			</List>
		{/if}
	{/if}
</section>

<style>
	.by-role {
		color: var(--text-2);
	}
	.help {
		margin: 0 0 var(--space-4);
		color: var(--text-2);
	}
</style>
