<script lang="ts">
	/**
	 * Sales settings, Email section (`#email`): the signed-in person's own Google connection, and
	 * for holders of `sales.settings` the email and brochure templates with the brochure file.
	 * Templates use `{{first_name|there}}`, `{{company}}` and `{{rep_name}}`.
	 */
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import Field from '$lib/ui/Field.svelte';
	import Select from '$lib/ui/Select.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import ConnectGoogle from './ConnectGoogle.svelte';
	import { OUTCOME, type GoogleStatus, type TemplateRow } from './types';
	import SettingsFoot from '../settings/SettingsFoot.svelte';

	const KINDS = [
		{ value: 'email', label: 'Email' },
		{ value: 'brochure', label: 'Brochure' }
	];

	const MAX_PDF = 15 * 1024 * 1024;

	let status = $state<GoogleStatus | null>(null);
	let templates = $state<TemplateRow[]>([]);
	let message = $state('');
	const mutator = createMutator();

	const canEdit = $derived(!!page.data.me?.sales_caps?.includes('sales.settings') && !page.data.me?.preview_of);
	const outcome = $derived(OUTCOME[page.url.searchParams.get('google') ?? '']);

	async function load() {
		try {
			const res = await api(fetch, '/api/sales/google');
			if (res.ok) status = (await res.json()) as GoogleStatus;
			if (canEdit) {
				const t = await api(fetch, '/api/sales/email/templates');
				if (t.ok) templates = (await t.json()) as TemplateRow[];
			}
		} catch {
			message = 'Email settings could not be loaded. Check your connection and try again.';
		}
	}

	onMount(load);

	async function disconnect() {
		const r = await mutator.run(() => sendJson(fetch, 'DELETE', '/api/sales/google'), {
			done: 'Google is disconnected',
			invalidate: false,
			onOk: load
		});
		message = messageOf(r);
	}

	function addTemplate() {
		templates.push({ id: '', kind: 'email', name: '', subject: '', body: '', link: null, active: true, file: null });
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		const body = {
			templates: templates.map((t) => ({
				...(t.id ? { id: t.id } : {}),
				kind: t.kind,
				name: t.name.trim(),
				subject: t.subject,
				body: t.body,
				link: t.link?.trim() ? t.link.trim() : null,
				active: t.active
			}))
		};
		const r = await mutator.run<TemplateRow[]>(() => sendJson(fetch, 'PUT', '/api/sales/email/templates', body), {
			done: 'Templates saved',
			invalidate: false,
			messages: {
				invalid_template: 'Each template needs a name; a link must start with https://.',
				name_taken: 'Two templates have the same name.'
			},
			onOk: (data) => {
				if (data) templates = data;
			}
		});
		message = messageOf(r);
	}

	async function upload(t: TemplateRow, input: HTMLInputElement) {
		const file = input.files?.[0];
		input.value = '';
		if (!file) return;
		if (file.type !== 'application/pdf' && !file.name.toLowerCase().endsWith('.pdf')) {
			toast('Choose a PDF file.', 'error');
			return;
		}
		if (file.size > MAX_PDF) {
			toast('The file is larger than 15 MB.', 'error');
			return;
		}
		const r = await mutator.run<TemplateRow>(
			() =>
				api(fetch, `/api/sales/email/templates/${t.id}/attachment?file_name=${encodeURIComponent(file.name)}`, {
					method: 'POST',
					headers: { 'content-type': 'application/pdf' },
					body: file
				}),
			{
				done: `${file.name} is the brochure file now`,
				invalidate: false,
				messages: { not_a_pdf: 'That file is not a PDF.', too_large: 'The file is larger than 15 MB.' },
				onOk: (data) => {
					if (data) t.file = data.file;
				}
			}
		);
		if (r.status === 'error') toast(messageOf(r), 'error');
	}

	const size = (bytes: number) => (bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`);
</script>

<section id="email" class="settings" aria-labelledby="email-settings-title" data-testid="email-settings">
	<h2 id="email-settings-title">Email and meetings</h2>
	{#if outcome}
		<p class="outcome" class:bad={!outcome.ok} role="status" data-testid="google-outcome">{outcome.text}</p>
	{/if}
	{#if status}
		<ConnectGoogle {status} returnTo="/sales/settings/email" ondisconnect={disconnect} />
	{/if}

	{#if canEdit}
		<form class="ui-form templates" onsubmit={save} novalidate>
			<h3>Templates</h3>
			<p class="hint">Use {'{{first_name|there}}'}, {'{{company}}'} and {'{{rep_name}}'}; they are filled in for each person.</p>
			{#each templates as t, i (t.id || `new-${i}`)}
				<fieldset class="template" data-testid="email-template-row">
					<legend>{t.name || 'New template'} · {t.kind === 'brochure' ? 'Brochure' : 'Email'}</legend>
					{#if !t.id}
						<Field label="Kind">
							{#snippet children(a)}
								<Select bind:value={t.kind} options={KINDS} {...a.kit} />
							{/snippet}
						</Field>
					{/if}
					<Field label="Name">
						{#snippet children(a)}<input class="input" type="text" maxlength="120" bind:value={t.name} {...a.input} />{/snippet}
					</Field>
					<Field label="Subject">
						{#snippet children(a)}<input class="input" type="text" maxlength="300" bind:value={t.subject} {...a.input} />{/snippet}
					</Field>
					<Field label="Message" width="full">
						{#snippet children(a)}<textarea class="input" rows="6" bind:value={t.body} {...a.input}></textarea>{/snippet}
					</Field>
					{#if t.kind === 'brochure'}
						<Field label="Link" optional hint="Sent under the message, as well as or instead of a file">
							{#snippet children(a)}<input class="input" type="url" bind:value={t.link} {...a.input} />{/snippet}
						</Field>
						{#if t.id}
							<div class="file">
								<span>{t.file ? `File: ${t.file.file_name} (${size(t.file.bytes)})` : 'No file yet'}</span>
								<label class="btn quiet">
									{t.file ? 'Replace the PDF' : 'Add a PDF'}
									<input class="visually-hidden" type="file" accept="application/pdf" onchange={(e) => upload(t, e.currentTarget)} data-testid="brochure-file" />
								</label>
							</div>
						{/if}
					{/if}
					<label class="check"><input type="checkbox" class="switch" role="switch" bind:checked={t.active} /> In use</label>
				</fieldset>
			{/each}
			<FormMessage {message} />
			<SettingsFoot>
				<button type="button" class="btn quiet" onclick={addTemplate}>Add a template</button>
				<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} data-testid="templates-save">Save</button>
			</SettingsFoot>
		</form>
	{:else if message}
		<FormMessage {message} />
	{/if}
</section>

<style>
	.settings {
		display: grid;
		gap: var(--space-4);
		margin-top: 0;
	}
	h2,
	h3 {
		margin: 0;
	}
	.outcome {
		margin: 0;
	}
	.outcome.bad {
		color: var(--danger);
	}
	.hint {
		margin: 0;
		color: var(--text-2);
	}
	.template {
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		padding: var(--space-3) var(--space-4);
		display: grid;
		gap: var(--space-3);
	}
	legend {
		font: var(--t-label);
		padding: 0 var(--space-1);
	}
	.file {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	.visually-hidden {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip: rect(0 0 0 0);
		white-space: nowrap;
	}
	.actions {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
</style>
