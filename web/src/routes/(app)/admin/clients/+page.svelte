<script lang="ts">
	import { onMount } from 'svelte';
	import { invalidateAll } from '$app/navigation';
	import { postJson } from '$lib/api/client';
	import { COMPANY_MESSAGES, errorText } from '$lib/admin/errors';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { toast } from '$lib/ui/toast.svelte';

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
			toast(`${name.trim()} added.`);
			name = '';
			await invalidateAll();
		} else {
			message = await errorText(res, COMPANY_MESSAGES);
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
	<input id="company" class="field" type="text" maxlength="120" bind:value={name} autocomplete="off" />
	<FormMessage {message} />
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
		overflow-wrap: anywhere;
		padding: var(--space-3) var(--space-5);
	}
	.add {
		max-width: 28rem;
		display: grid;
		gap: var(--space-2);
	}
</style>
