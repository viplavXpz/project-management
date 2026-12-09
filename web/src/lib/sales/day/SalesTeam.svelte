<script lang="ts">
	/**
	 * The sales team (foundation review I6): an Admin gives each person Sales rep, Sales lead or
	 * no sales role. Shown only to someone who manages users; the API answers 404 to anyone else.
	 */
	import { browser } from '$app/env';
	import { api, sendJson } from '$lib/api/client';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { ROLES, roleConfirm } from './team';
	import type { TeamMember } from './types';

	let people = $state<TeamMember[]>([]);
	let loaded = $state(false);
	let message = $state('');
	let attempt = $state(0);
	// Redraws the role selects after a cancelled or refused change, so they show the role held.
	let shown = $state(0);
	const mutator = createMutator();

	async function load() {
		const res = await api(fetch, '/api/sales/reps/team');
		people = res.ok ? ((await res.json()) as { people: TeamMember[] }).people : [];
		loaded = true;
	}

	$effect(() => {
		if (browser) void load();
	});

	async function setRole(p: TeamMember, value: string) {
		const before = p.role ?? '';
		const label = ROLES.find((r) => r.value === value)?.label ?? 'None';
		// Asked first: a role is a deliberate grant, and a Sales lead sees every sales record.
		const ask = roleConfirm(p.name, before, value);
		if (!ask || !(await confirmAction(ask))) {
			shown++;
			return;
		}
		const result = await mutator.run(
			() => sendJson(fetch, 'PUT', `/api/sales/reps/${p.user_id}/role`, { role: value || null }),
			{
				done: value ? `${p.name} is now ${label}` : `${p.name} has no sales role now`,
				invalidate: false,
				onOk: load
			}
		);
		message = messageOf(result);
		if (result.status === 'error') {
			p.role = before || null;
			people = [...people];
			attempt++;
			shown++;
		}
	}
</script>

<section class="team" aria-labelledby="sales-team" data-testid="sales-team">
	<h2 id="sales-team" class="title">Sales team</h2>
	<p class="meta">Who can use the sales area. A Sales rep sees only their own people; a Sales lead sees everything in sales.</p>
	<FormMessage {message} {attempt} />
	{#if loaded && people.length === 0}
		<EmptyState line="Nobody on the studio side yet." />
	{:else}
		<table class="table">
			<caption class="sr-only">Sales roles</caption>
			<thead><tr><th scope="col">Person</th><th scope="col">Sales role</th></tr></thead>
			<tbody>
				{#each people as p (p.user_id)}
					<tr data-testid="team-row">
						<td>{p.name}{#if p.email}<span class="email"> · {p.email}</span>{/if}</td>
						<td>
							{#key shown}
								<Select label="Sales role of {p.name}" value={p.role ?? ''} options={ROLES} onValueChange={(v) => setRole(p, v)} testid="team-role" />
							{/key}
						</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
</section>

<style>
	.team {
		margin-top: var(--space-8, 2.5rem);
	}
	.title {
		margin: 0 0 var(--space-2);
		font: var(--t-head);
	}
	.meta {
		margin: 0 0 var(--space-4);
		color: var(--text-2);
	}
	.table {
		width: 100%;
		border-collapse: collapse;
	}
	.table th,
	.table td {
		padding: var(--space-2) var(--space-3);
		border-bottom: 1px solid var(--border);
		text-align: left;
	}
	.email {
		color: var(--text-2);
	}
</style>
