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
	import { roleLine, takesLeadsError } from './team-settings';

	let people = $state<TeamMember[]>([]);
	let loaded = $state(false);
	let message = $state('');
	let attempt = $state(0);
	let busy = $state('');
	const mutator = createMutator();
	const canPeople = $derived(!!page.data.me?.studio_caps?.includes('users.manage'));

	async function load() {
		const res = await api(fetch, '/api/sales/reps/team');
		people = res.ok ? ((await res.json()) as { people: TeamMember[] }).people : [];
		loaded = true;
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

<section aria-labelledby="team-settings-h" data-testid="team-settings">
	<h2 id="team-settings-h">Team</h2>
	<p class="help">
		Everyone on the studio side, with their one role. Roles are changed in
		{#if canPeople}<a href="/settings/people">Settings &gt; People</a>{:else}Settings &gt; People{/if}.
		An Admin who takes leads appears among the reps, gets a Today list and can be given leads.
	</p>
	<FormMessage {message} {attempt} />
	{#if loaded}
		<List label="Team" count={people.length} hideLabel testid="team-settings-list">
			{#snippet empty()}<EmptyState line="Nobody on the studio side yet." />{/snippet}
			{#each people as p (p.user_id)}
				<ListRow name={p.name} detail={`${roleLine(p)}${p.email ? ` · ${p.email}` : ''}`} testid="team-row">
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
						{/if}
					{/snippet}
				</ListRow>
			{/each}
		</List>
	{/if}
</section>

<style>
	h2 {
		margin: 0 0 var(--space-2);
		font: var(--t-head);
	}
	.help {
		margin: 0 0 var(--space-4);
		color: var(--text-2);
	}
</style>
