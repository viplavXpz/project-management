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
		/** The project's id: two projects of one client may share a name. */
		id: string;
		project: string;
		people: Person[] | null;
	}
	let seen = $state<{ of: string; rows: Seen[] } | null>(null);

	$effect(() => {
		const c = company;
		if (!c) return;
		const of = c.id;
		seen = { of, rows: c.projects.map((p) => ({ id: p.id, project: p.name, people: null })) };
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

	/** From 10 clients a search box finds one by name. */
	let query = $state('');
	const searching = $derived(data.companies.length > 10);
	const shown = $derived(searching && query.trim() ? data.companies.filter((c) => c.name.toLowerCase().includes(query.trim().toLowerCase())) : data.companies);
	const statusWord: Record<string, string> = { active: '', invited: 'invited', expired: 'invitation expired', withdrawn: 'withdrawn' };
	const projectsText = (n: number) => (n === 0 ? 'No projects yet' : `${n} ${n === 1 ? 'project' : 'projects'}`);
</script>

<svelte:head>
	<title>Clients · Settings · Xperienz</title>
</svelte:head>

<PageHeader title="Clients" meta="Client people are invited from their project.">
	{#snippet side()}<button type="button" class="btn" onclick={() => (adding = true)}>Add client</button>{/snippet}
</PageHeader>

{#if searching}
	<div class="search" role="search">
		<label>
			<span class="sr-only">Search clients</span>
			<input class="input" type="search" placeholder="Search clients" autocomplete="off" bind:value={query} />
		</label>
	</div>
{/if}

<List label="Client companies" count={shown.length} hideLabel filtered={searching && query.trim() ? { note: `Showing ${shown.length} of ${data.companies.length}`, onclear: () => (query = '') } : undefined} columns={{ name: 'Client', detail: 'Projects' }}>
	{#snippet empty()}<EmptyState line="No clients yet." action={{ label: 'Add client', onclick: () => (adding = true) }} />{/snippet}
	{#each shown as c (c.id)}
		<ListRow
			name={c.name}
			detail={projectsText(c.projects.length)}
			onopen={() => panel.open(c.id)}
			selected={panel.id === c.id}
			testid="company-row"
		/>
	{/each}
</List>

<SidePanel key={company ? panel.id : null} title={company?.name ?? ''} onclose={panel.close} backLabel="Back to clients">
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
					{#each seen.rows as row (row.id)}
						{#if row.people && row.people.length > 0}
							<p class="project"><a href={`/projects/${row.id}/people`}>{row.project}</a></p>
							<table class="people" data-testid="company-people">
								<caption class="sr-only">People on {row.project}</caption>
								<thead>
									<tr><th scope="col">Name</th><th scope="col">Email</th><th scope="col">Role</th></tr>
								</thead>
								<tbody>
									{#each row.people as person (person.user_id)}
										<tr>
											<th scope="row">{person.name}{#if statusWord[person.status] ?? person.status}<span class="muted"> ({statusWord[person.status] ?? person.status})</span>{/if}</th>
											<td class="muted">{person.email ?? ''}</td>
											<td class="muted">{person.role_name}</td>
										</tr>
									{/each}
								</tbody>
							</table>
						{/if}
					{/each}
					{#if seen.rows.every((r) => r.people && r.people.length === 0) || seen.rows.length === 0}
						<p class="muted">No client people yet. Invite them from a project.</p>
					{/if}
					{#if company.projects.length > 0}
						<p class="invite">To invite someone, open the project's People tab:
							{#each company.projects as p, i (p.id)}{i > 0 ? ', ' : ' '}<a href={`/projects/${p.id}/people`}>{p.name}</a>{/each}.</p>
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
	.search {
		max-width: 24rem;
		margin: 0 0 var(--space-4);
	}
	.people {
		width: 100%;
		border-collapse: collapse;
	}
	.people th,
	.people td {
		padding: var(--space-2) var(--space-2) var(--space-2) 0;
		text-align: left;
		vertical-align: top;
		border-bottom: 1px solid var(--border);
		font-weight: 400;
		overflow-wrap: anywhere;
	}
	.people thead th {
		color: var(--text-2);
		font: var(--t-label);
	}
	.muted {
		color: var(--text-2);
	}
	.invite {
		margin: var(--space-3) 0 0;
	}
	form {
		display: grid;
		gap: var(--space-4);
	}
</style>
