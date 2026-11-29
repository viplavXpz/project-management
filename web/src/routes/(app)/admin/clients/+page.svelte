<script lang="ts">
	import { onMount } from 'svelte';
	import { invalidateAll } from '$app/navigation';
	import { postJson } from '$lib/api/client';
	import { errorText } from '$lib/admin/errors';

	let { data } = $props();

	let name = $state('');
	let busy = $state(false);
	let message = $state('');
	let ready = $state(false);
	onMount(() => (ready = true));

	async function add(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		busy = true;
		message = '';
		const res = await postJson(fetch, '/api/companies', { name: name.trim() });
		busy = false;
		if (res.status === 201) {
			name = '';
			await invalidateAll();
		} else {
			message = await errorText(res);
		}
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
	<input id="company" class="field" type="text" bind:value={name} autocomplete="off" />
	{#if message}<p class="error-text" role="alert">{message}</p>{/if}
	<p><button class="btn" type="submit" disabled={!ready || busy || !name.trim()}>Add company</button></p>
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
		padding: var(--space-3) var(--space-5);
	}
	.add {
		max-width: 28rem;
		display: grid;
		gap: var(--space-2);
	}
</style>
