<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import { goto, invalidateAll } from '$app/navigation';
	import { postJson } from '$lib/api/client';
	import { COMPANY_MESSAGES } from '$lib/admin/errors';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';

	let { data } = $props();

	// The form starts from what the page loaded; later changes are the person's own.
	let companies = $state(untrack(() => [...data.companies]));
	let companyId = $state('');
	let newCompany = $state('');
	let addingCompany = $state(untrack(() => data.companies.length === 0));
	let companyMessage = $state('');
	let code = $state('');
	let name = $state('');
	let jobType = $state('');
	let templateId = $state('');
	let roundLimit = $state<number | null>(3);
	let sendMode = $state('any_member');
	const mutator = createMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
	let message = $state('');
	let tried = $state(false);
	// A problem only the server can know (the code is taken): shown on the code field.
	let codeTaken = $state('');
	let codeInput: HTMLInputElement | undefined = $state();
	let companyInput: HTMLInputElement | undefined = $state();
	// Disabled until interactive: a native submit would put what was typed into the URL.
	let ready = $state(false);
	onMount(() => (ready = true));

	// Field problems found before anything is sent (shown once the person tries to submit).
	const codeProblem = $derived(
		codeTaken ||
		(!code.trim()
			? 'Enter a project code.'
			: /\s/.test(code.trim())
				? 'A project code has no spaces (use - or _ instead).'
				: '')
	);
	const nameProblem = $derived(!name.trim() ? 'Enter a project name.' : '');
	const roundsProblem = $derived(
		roundLimit === null || !Number.isInteger(roundLimit) || roundLimit < 0 || roundLimit > 20
			? 'Enter a whole number from 0 to 20.'
			: ''
	);
	// While "Add a client company" is open, the project would otherwise go to the company that
	// was selected before (which is no longer on screen): the new company is saved first.
	const companyProblem = $derived(
		addingCompany
			? companies.length > 0
				? 'Save the new company first, or choose an existing one.'
				: 'Save the client company first.'
			: !companyId
				? 'Choose or add a client company first.'
				: ''
	);

	async function openAddCompany() {
		addingCompany = true;
		companyMessage = '';
		await tick();
		companyInput?.focus();
	}

	async function addCompany() {
		if (mutator.busy) return;
		companyMessage = '';
		if (!newCompany.trim()) {
			companyMessage = 'Enter the company name.';
			companyInput?.focus();
			return;
		}
		const result = await mutator.run<{ id: string; name: string }>(
			() => postJson(fetch, '/api/companies', { name: newCompany.trim() }),
			{
				messages: COMPANY_MESSAGES,
				done: (created) => `${created?.name ?? 'The company'} added.`,
				// The form keeps its own list: nothing on this page needs reloading.
				invalidate: false,
				onOk: (created) => {
					if (!created) return;
					companies = [...companies, created].sort((a, b) => a.name.localeCompare(b.name));
					companyId = created.id;
					newCompany = '';
					addingCompany = false;
				},
				fallback: () => document.getElementById('company')
			}
		);
		companyMessage = messageOf(result);
		if (result.status === 'error') companyInput?.focus();
	}

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (mutator.busy) return;
		tried = true;
		message = '';
		if (companyProblem || codeProblem || nameProblem || roundsProblem) {
			await tick();
			(addingCompany ? companyInput : document.querySelector<HTMLElement>('[aria-invalid="true"]'))?.focus();
			return;
		}
		const result = await mutator.run<{ id: string }>(
			() =>
				postJson(fetch, '/api/projects', {
					company_id: companyId,
					code: code.trim(),
					name: name.trim(),
					job_type: jobType.trim() || undefined,
					round_limit: roundLimit,
					feedback_send_mode: sendMode,
					template_id: templateId || undefined
				}),
			{
				done: 'Project created.',
				invalidate: false,
				messages: COMPANY_MESSAGES,
				onOk: async (created) => {
					await invalidateAll();
					if (created) await goto(`/projects/${created.id}`);
				}
			}
		);
		if (result.status === 'error' && result.code === 'code_taken') {
			codeTaken = result.message;
			await tick();
			codeInput?.focus();
		} else {
			message = messageOf(result);
		}
	}
</script>

<svelte:head>
	<title>New project · Xperienz</title>
</svelte:head>

<p><a class="back" href="/">← Projects</a></p>
<h1>New project</h1>

<form class="card" onsubmit={submit} novalidate>
	<label for="company">Client company</label>
	{#if companies.length > 0 && !addingCompany}
		<select
			id="company"
			class="input"
			bind:value={companyId}
			aria-invalid={tried && companyProblem ? 'true' : undefined}
		>
			<option value="" disabled>Choose a client company</option>
			{#each companies as c (c.id)}
				<option value={c.id}>{c.name}</option>
			{/each}
		</select>
		<button type="button" class="link-button" onclick={openAddCompany}>Add a client company</button>
	{:else}
		<div class="inline">
			<input
				id="new-company"
				class="input"
				type="text"
				placeholder="Company name"
				aria-label="New company name"
				maxlength="120"
				bind:this={companyInput}
				bind:value={newCompany}
				autocomplete="off"
				aria-invalid={tried && companyProblem ? 'true' : undefined}
				aria-describedby={tried && companyProblem ? 'company-error' : undefined}
				onkeydown={(e) => {
					if (e.key === 'Enter') {
						e.preventDefault();
						void addCompany();
					}
				}}
			/>
			<button type="button" class="btn secondary nowrap" disabled={!ready} aria-disabled={waiting} onclick={addCompany}>
				Save company
			</button>
		</div>
		<FormMessage message={companyMessage} />
		{#if companies.length > 0}
			<button type="button" class="link-button" onclick={() => ((addingCompany = false), (companyMessage = ''))}>
				Choose an existing company
			</button>
		{/if}
	{/if}
	{#if tried && companyProblem}<p id="company-error" class="error-text field-error">{companyProblem}</p>{/if}

	<label for="code">Project code</label>
	<input
		id="code"
		class="input"
		type="text"
		maxlength="40"
		bind:this={codeInput}
		bind:value={code}
		oninput={() => (codeTaken = '')}
		autocomplete="off"
		placeholder="KES-2027-01"
		aria-invalid={tried && codeProblem ? 'true' : undefined}
		aria-describedby="code-help{tried && codeProblem ? ' code-error' : ''}"
	/>
	<p id="code-help" class="hint">Up to 40 characters, no spaces. Codes are unique, ignoring capitals.</p>
	{#if tried && codeProblem}<p id="code-error" class="error-text field-error">{codeProblem}</p>{/if}

	<label for="name">Project name</label>
	<input
		id="name"
		class="input"
		type="text"
		maxlength="120"
		bind:value={name}
		autocomplete="off"
		aria-invalid={tried && nameProblem ? 'true' : undefined}
		aria-describedby={tried && nameProblem ? 'name-error' : undefined}
	/>
	{#if tried && nameProblem}<p id="name-error" class="error-text field-error">{nameProblem}</p>{/if}

	<label for="job">Kind of job <span class="muted">(optional, e.g. 3D video, ad, render)</span></label>
	<input id="job" class="input" type="text" maxlength="60" bind:value={jobType} autocomplete="off" />

	<label for="template">Start from a template</label>
	<select id="template" class="input" bind:value={templateId}>
		<option value="">No template</option>
		{#each data.templates as t (t.id)}
			<option value={t.id}>{t.name}</option>
		{/each}
	</select>

	<label for="rounds">Review rounds included</label>
	<input
		id="rounds"
		class="input"
		type="number"
		min="0"
		max="20"
		step="1"
		inputmode="numeric"
		bind:value={roundLimit}
		aria-invalid={tried && roundsProblem ? 'true' : undefined}
		aria-describedby={tried && roundsProblem ? 'rounds-error rounds-help' : 'rounds-help'}
	/>
	<p id="rounds-help" class="hint" data-testid="rounds-help">
		{roundLimit === 0
			? 'Every feedback round needs your OK: each send arrives as an extra round for a Lead to accept.'
			: 'Past this, a send arrives as an extra round for a Lead to accept or decline.'}
	</p>
	{#if tried && roundsProblem}<p id="rounds-error" class="error-text field-error">{roundsProblem}</p>{/if}

	<label for="mode">Who can send feedback</label>
	<select id="mode" class="input" bind:value={sendMode}>
		<option value="any_member">Anyone at the client (default)</option>
		<option value="client_lead_only">Only client leads</option>
	</select>

	<FormMessage {message} />
	<p>
		<button class="btn" type="submit" disabled={!ready} aria-disabled={waiting}>{mutator.busy ? 'Creating…' : 'Create project'}</button>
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
		flex-wrap: wrap;
		gap: var(--space-3);
	}
	.inline .input {
		flex: 1 1 12rem;
	}
	.nowrap {
		white-space: nowrap;
	}
	.field-error {
		margin: 0;
	}
	select.input {
		text-overflow: ellipsis;
	}
	.back {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
	}
	p {
		margin: 0;
	}
</style>
