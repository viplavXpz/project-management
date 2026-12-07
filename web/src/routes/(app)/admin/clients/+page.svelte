<script lang="ts">
	import { api, postJson } from '$lib/api/client';
	import { COMPANY_MESSAGES } from '$lib/admin/errors';
	import type { components } from '$lib/api/schema';
	import { rowDay } from '$lib/format';
	import Dialog from '$lib/ui/Dialog.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import SidePanel from '$lib/ui/SidePanel.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { usePanel } from '$lib/ui/panel.svelte';

	type Person = components['schemas']['ProjectPersonStudio'];

	let { data } = $props();

	const panel = usePanel();
	const company = $derived(data.companies.find((c) => c.id === panel.id));

	// ---- add a company ----
	let adding = $state(false);
	let name = $state('');
	let message = $state('');
	const mutator = createMutator();

	async function add(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		const added = name.trim();
		if (!added) return;
		const result = await mutator.run(() => postJson(fetch, '/api/companies', { name: added }), {
			messages: COMPANY_MESSAGES,
			done: `${added} added`,
			onOk: () => {
				name = '';
				adding = false;
			}
		});
		message = messageOf(result);
	}

	// ---- the people of the open company: read from each of its projects when it opens ----
	interface Seen {
		project: string;
		people: Person[] | null;
	}
	let seen = $state<{ of: string; rows: Seen[] } | null>(null);

	$effect(() => {
		const c = company;
		if (!c) return;
		const of = c.id;
		seen = { of, rows: c.projects.map((p) => ({ project: p.name, people: null })) };
		void Promise.all(
			c.projects.map(async (p, i) => {
				try {
					const res = await api(fetch, `/api/projects/${p.id}/people`);
					const body = res.ok ? ((await res.json()) as { people?: Person[] }) : null;
					if (seen?.of === of) seen.rows[i].people = body?.people ?? [];
				} catch {
					if (seen?.of === of) seen.rows[i].people = [];
				}
			})
		);
	});

	const statusWord: Record<string, string> = { active: '', invited: 'invited', expired: 'invitation expired', withdrawn: 'withdrawn' };
	const projectsText = (n: number) => (n === 0 ? 'No projects yet' : `${n} ${n === 1 ? 'project' : 'projects'}`);
</script>

<svelte:head>
	<title>Clients · Xperienz</title>
</svelte:head>

<PageHeader title="Clients" meta="Client people are invited from their project.">
	{#snippet side()}<button type="button" class="btn" onclick={() => (adding = true)}>Add client</button>{/snippet}
</PageHeader>

<List label="Client companies" count={data.companies.length} hideLabel>
	{#snippet empty()}<EmptyState line="No clients yet." action={{ label: 'Add client', onclick: () => (adding = true) }} />{/snippet}
	{#each data.companies as c (c.id)}
		<ListRow
			name={c.name}
			detail={projectsText(c.projects.length)}
			onopen={() => panel.open(c.id)}
			selected={panel.id === c.id}
			testid="company-row"
		/>
	{/each}
</List>

<SidePanel key={company ? panel.id : null} title={company?.name ?? ''} onclose={panel.close}>
	{#if company}
		<div class="panel">
			<section aria-labelledby="c-projects">
				<h3 id="c-projects" class="label">Projects</h3>
				{#if company.projects.length === 0}
					<p class="muted">No projects yet.</p>
				{:else}
					<ul class="plain" data-testid="company-projects">
						{#each company.projects as p (p.id)}
							<li>
								<a href={`/projects/${p.id}`}>{p.name}</a>
								<span class="muted">{p.archived ? 'Archived' : p.delivery_date ? `Delivery ${rowDay(p.delivery_date)}` : ''}</span>
							</li>
						{/each}
					</ul>
				{/if}
			</section>
			<section aria-labelledby="c-people">
				<h3 id="c-people" class="label">People</h3>
				{#if seen?.of === company.id}
					{#each seen.rows as row (row.project)}
						{#if row.people && row.people.length > 0}
							<p class="project">{row.project}</p>
							<ul class="plain" data-testid="company-people">
								{#each row.people as person (person.user_id)}
									<li>
										<span>{person.name}</span>
										<span class="muted">{[person.role_name, statusWord[person.status] ?? person.status].filter(Boolean).join(', ')}</span>
									</li>
								{/each}
							</ul>
						{/if}
					{/each}
					{#if seen.rows.every((r) => r.people && r.people.length === 0) || seen.rows.length === 0}
						<p class="muted">No client people yet. Invite them from a project.</p>
					{/if}
				{/if}
			</section>
		</div>
	{/if}
</SidePanel>

<Dialog bind:open={adding} title="Add client" size="sm">
	<form onsubmit={add} novalidate>
		<Field label="Company name">
			{#snippet children(a)}<input class="input" type="text" maxlength="120" bind:value={name} autocomplete="off" {...a.input} />{/snippet}
		</Field>
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (adding = false)}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={mutator.busy || !name.trim() ? 'true' : undefined}>Add client</button>
		</div>
	</form>
</Dialog>

<style>
	.panel {
		display: grid;
		gap: var(--space-5);
	}
	.label {
		margin: 0 0 var(--space-2);
		font: var(--t-label);
		color: var(--text-2);
	}
	.project {
		margin: var(--space-3) 0 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.plain {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.plain li {
		display: flex;
		justify-content: space-between;
		gap: var(--space-3);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	form {
		display: grid;
		gap: var(--space-4);
	}
</style>
