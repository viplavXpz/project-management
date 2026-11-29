<script lang="ts">
	import { onMount } from 'svelte';
	import { postJson } from '$lib/api/client';
	import { COMPANY_MESSAGES } from '$lib/admin/errors';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';

	let { data } = $props();

	let name = $state('');
	const mutator = createMutator();
	let message = $state('');
	let ready = $state(false);
	onMount(() => (ready = true));

	async function add(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		const added = name.trim();
		const result = await mutator.run(() => postJson(fetch, '/api/companies', { name: added }), {
			messages: COMPANY_MESSAGES,
			done: `${added} added.`,
			onOk: () => void (name = ''),
			// The button is disabled once the field is empty: back to the field for the next one.
			fallback: () => document.getElementById('company')
		});
		message = messageOf(result);
	}
</script>

<svelte:head>
	<title>Clients · Xperienz</title>
</svelte:head>

<h1>Clients</h1>
<p class="muted">Client companies. Projects belong to one; people from the client side are invited to a project, not to a company.</p>

{#if data.companies.length === 0}
	<p class="muted">No client companies yet.</p>
{:else}
	<ul class="list">
		{#each data.companies as company (company.id)}
			<li class="card">{company.name}</li>
		{/each}
	</ul>
{/if}

<form class="card add" onsubmit={add} novalidate>
	<label for="company">Add a client company</label>
	<input id="company" class="field" type="text" maxlength="120" bind:value={name} autocomplete="off" />
	<FormMessage {message} />
	<p><button class="btn" type="submit" disabled={!ready || !name.trim()} aria-disabled={mutator.busy ? 'true' : undefined}>Add company</button></p>
</form>

<style>
	.list {
		list-style: none;
		padding: 0;
		margin: var(--space-4) 0;
		display: grid;
		gap: var(--space-2);
	}
	.list .card {
		overflow-wrap: anywhere;
		padding: var(--space-3) var(--space-5);
	}
	.add {
		max-width: 28rem;
		display: grid;
		gap: var(--space-2);
	}
</style>
