<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { goto, invalidateAll } from '$app/navigation';
	import { postJson } from '$lib/api/client';
	import { errorText } from '$lib/admin/errors';

	let { data } = $props();

	// The form starts from what the page loaded; later changes are the person's own.
	let companies = $state(untrack(() => [...data.companies]));
	let companyId = $state(untrack(() => data.companies[0]?.id ?? ''));
	let newCompany = $state('');
	let addingCompany = $state(false);
	let code = $state('');
	let name = $state('');
	let jobType = $state('');
	let templateId = $state('');
	let roundLimit = $state(3);
	let sendMode = $state('any_member');
	let busy = $state(false);
	let message = $state('');
	// Disabled until interactive: a native submit would put what was typed into the URL.
	let ready = $state(false);
	onMount(() => (ready = true));

	async function addCompany() {
		if (busy || !newCompany.trim()) return;
		busy = true;
		message = '';
		const res = await postJson(fetch, '/api/companies', { name: newCompany.trim() });
		busy = false;
		if (res.status === 201) {
			const created = await res.json();
			companies = [...companies, created].sort((a, b) => a.name.localeCompare(b.name));
			companyId = created.id;
			newCompany = '';
			addingCompany = false;
		} else {
			message = await errorText(res);
		}
	}

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		busy = true;
		message = '';
		const res = await postJson(fetch, '/api/projects', {
			company_id: companyId,
			code: code.trim(),
			name: name.trim(),
			job_type: jobType.trim() || undefined,
			round_limit: roundLimit,
			feedback_send_mode: sendMode,
			template_id: templateId || undefined
		});
		busy = false;
		if (res.status === 201) {
			const created = await res.json();
			await invalidateAll();
			await goto(`/projects/${created.id}`);
		} else {
			message = await errorText(res);
		}
	}
</script>

<svelte:head>
	<title>New project · Xperienz</title>
</svelte:head>

<p><a href="/">← Projects</a></p>
<h1>New project</h1>

<form class="card" onsubmit={submit} novalidate>
	<label for="company">Client company</label>
	{#if companies.length > 0 && !addingCompany}
		<select id="company" class="field" bind:value={companyId}>
			{#each companies as c (c.id)}
				<option value={c.id}>{c.name}</option>
			{/each}
		</select>
		<p><button type="button" class="link" onclick={() => (addingCompany = true)}>Add a client company</button></p>
	{:else}
		<div class="inline">
			<input
				id="new-company"
				class="field"
				type="text"
				placeholder="Company name"
				aria-label="New company name"
				bind:value={newCompany}
				autocomplete="off"
			/>
			<button type="button" class="btn secondary" disabled={!ready || busy} onclick={addCompany}>
				Save company
			</button>
		</div>
		{#if companies.length > 0}
			<p><button type="button" class="link" onclick={() => (addingCompany = false)}>Choose an existing company</button></p>
		{/if}
	{/if}

	<label for="code">Project code</label>
	<input id="code" class="field" type="text" bind:value={code} required autocomplete="off" placeholder="KES-2027-01" />

	<label for="name">Project name</label>
	<input id="name" class="field" type="text" bind:value={name} required autocomplete="off" />

	<label for="job">Kind of job <span class="muted">(optional, e.g. 3D video, ad, render)</span></label>
	<input id="job" class="field" type="text" bind:value={jobType} autocomplete="off" />

	<label for="template">Start from a template</label>
	<select id="template" class="field" bind:value={templateId}>
		<option value="">No template: I'll add milestones myself</option>
		{#each data.templates as t (t.id)}
			<option value={t.id}>{t.name}</option>
		{/each}
	</select>

	<label for="rounds">Review cycles included</label>
	<input id="rounds" class="field" type="number" min="0" max="20" bind:value={roundLimit} />

	<label for="mode">Who can send feedback to the studio</label>
	<select id="mode" class="field" bind:value={sendMode}>
		<option value="any_member">Anyone from the client side</option>
		<option value="client_lead_only">Only a client lead</option>
	</select>

	{#if message}
		<p class="error-text" role="alert">{message}</p>
	{/if}
	<p>
		<button class="btn" type="submit" disabled={!ready || busy || !companyId || !code.trim() || !name.trim()}>
			Create project
		</button>
	</p>
</form>

<style>
	form {
		max-width: 34rem;
		display: grid;
		gap: var(--space-2);
	}
	label {
		margin-top: var(--space-3);
		color: var(--text-strong);
	}
	.inline {
		display: flex;
		gap: var(--space-3);
	}
	.link {
		background: none;
		border: 0;
		padding: 0;
		color: var(--accent);
		cursor: pointer;
		text-decoration: underline;
	}
</style>
