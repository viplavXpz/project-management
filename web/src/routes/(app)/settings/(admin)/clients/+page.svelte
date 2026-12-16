<script lang="ts">
	import { postJson } from '$lib/api/client';
	import { COMPANY_MESSAGES } from '$lib/admin/errors';
	import Dialog from '$lib/ui/Dialog.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';

	let { data } = $props();

	// ---- add a company ----
	let adding = $state(false);
	let name = $state('');
	let message = $state('');
	const mutator = createMutator();

	async function add(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		const added = name.trim();
		// One submit rule for every form dialog (review 4.6): always pressable, checked on press.
		if (!added) {
			message = 'Write the company name.';
			return;
		}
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

	/** From 10 clients a search box finds one by name. */
	let query = $state('');
	const searching = $derived(data.companies.length > 10);
	const shown = $derived(searching && query.trim() ? data.companies.filter((c) => c.name.toLowerCase().includes(query.trim().toLowerCase())) : data.companies);
	const projectsText = (n: number) => (n === 0 ? 'No projects yet' : `${n} ${n === 1 ? 'project' : 'projects'}`);
</script>

<svelte:head>
	<title>Client companies · Settings · Xperienz</title>
</svelte:head>

<PageHeader title="Client companies" meta="Companies you make projects for. Their people are invited from each project.">
	{#snippet side()}<button type="button" class="btn" onclick={() => (adding = true)}>Add company</button>{/snippet}
</PageHeader>

{#if searching}
	<div class="search" role="search">
		<label>
			<span class="sr-only">Search companies</span>
			<input class="input" type="search" placeholder="Search companies" autocomplete="off" bind:value={query} />
		</label>
	</div>
{/if}

<List label="Client companies" count={shown.length} hideLabel filtered={searching && query.trim() ? { note: `Showing ${shown.length} of ${data.companies.length}`, onclear: () => (query = '') } : undefined} columns={{ name: 'Company', detail: 'Projects' }}>
	{#snippet empty()}<EmptyState line="No client companies yet." action={{ label: 'Add company', onclick: () => (adding = true) }} />{/snippet}
	{#each shown as c (c.id)}
		<ListRow
			name={c.name}
			detail={projectsText(c.projects.length)}
			href="/companies/{c.id}"
			testid="company-row"
		/>
	{/each}
</List>

<Dialog bind:open={adding} title="Add a company" dirty={name.trim() !== ''}>
	<form onsubmit={add} novalidate>
		<Field label="Company name">
			{#snippet children(a)}<input class="input" type="text" maxlength="120" bind:value={name} autocomplete="off" {...a.input} />{/snippet}
		</Field>
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (adding = false)}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined}>Add company</button>
		</div>
	</form>
</Dialog>

<style>
	.search {
		max-width: 24rem;
		margin: 0 0 var(--space-4);
	}
	form {
		display: grid;
		gap: var(--space-4);
	}
</style>
