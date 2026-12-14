<script lang="ts">
	/**
	 * Settings > Sales > Email templates (`/settings/sales/email`, holders of `sales.settings`):
	 * the email and brochure templates with the brochure file. Templates use
	 * `{{first_name|there}}`, `{{company}}` and `{{rep_name}}`; the Insert buttons write them at the
	 * cursor (First name, Company, My name) and a preview shows the template for a sample person. The person's own Google connection
	 * is on Settings > You > Email and calendar (`GoogleConnection.svelte`).
	 */
	import { onMount, tick } from 'svelte';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import Field from '$lib/ui/Field.svelte';
	import Select from '$lib/ui/Select.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { INSERTS, SAMPLE, fillSample, insertCode } from './template-codes';
	import type { TemplateRow } from './types';
	import SaveBar from '$lib/ui/SaveBar.svelte';
	import { isDirty, snapshot } from '../settings/dirty';

	const KINDS = [
		{ value: 'email', label: 'Email' },
		{ value: 'brochure', label: 'Brochure' }
	];

	const MAX_PDF = 15 * 1024 * 1024;

	let templates = $state<TemplateRow[]>([]);
	let message = $state('');
	let sel = $state(0);
	let baseline = $state<string | null>(null);
	let saved = $state(false);
	const mutator = createMutator();

	const dirty = $derived(isDirty(templates.map(({ file: _f, ...t }) => t), baseline));
	$effect(() => {
		if (dirty) saved = false;
	});
	const t = $derived(templates[sel]);
	const me = $derived(page.data.me?.display_name ?? 'you');
	const sample = $derived(SAMPLE(me));

	// The Insert buttons write into the field the person was last in (the message unless it was the
	// subject), at its cursor.
	let subjectEl = $state<HTMLInputElement>();
	let bodyEl = $state<HTMLTextAreaElement>();
	let last = $state<'subject' | 'body'>('body');
	async function insert(code: string) {
		const subject = last === 'subject';
		const el = subject ? subjectEl : bodyEl;
		const t = templates[sel];
		if (!t) return;
		const r = insertCode(subject ? t.subject : t.body, el?.selectionStart ?? null, el?.selectionEnd ?? null, code);
		if (subject) t.subject = r.text;
		else t.body = r.text;
		await tick();
		el?.focus();
		el?.setSelectionRange(r.caret, r.caret);
	}

	const canEdit = $derived(!!page.data.me?.sales_caps?.includes('sales.settings') && !page.data.me?.preview_of);

	async function load() {
		try {
			if (canEdit) {
				const t = await api(fetch, '/api/sales/email/templates');
				if (t.ok) {
					templates = (await t.json()) as TemplateRow[];
					baseline = snapshot(templates.map(({ file: _f, ...r }) => r));
				}
			}
		} catch {
			message = 'The email templates could not be loaded. Check your connection and try again.';
		}
	}

	onMount(load);

	function addTemplate() {
		templates.push({ id: '', kind: 'email', name: '', subject: '', body: '', link: null, active: true, file: null });
		sel = templates.length - 1;
	}

	async function save(event?: SubmitEvent) {
		event?.preventDefault();
		if (!dirty) return;
		message = '';
		saved = false;
		const body = {
			templates: templates.map((t) => ({
				...(t.id ? { id: t.id } : {}),
				kind: t.kind,
				name: t.name.trim(),
				subject: t.subject,
				body: t.body,
				link: t.link?.trim() ? t.link.trim() : null,
				active: t.active,
				for_follow_ups: !!t.for_follow_ups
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
				sel = Math.min(sel, Math.max(0, templates.length - 1));
				baseline = snapshot(templates.map(({ file: _f, ...x }) => x));
				saved = true;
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

<section id="email" class="settings" aria-label="Email templates" data-testid="email-settings">

	{#if canEdit}
		<form class="ui-form templates" onsubmit={save} novalidate>
			<p class="hint">The email and brochure templates reps send from a lead's page. Each is filled in for the person it goes to.</p>
			<div class="split">
				<nav class="list" aria-label="Your templates" data-testid="email-template-list">
					<div class="list-head">
						<h2 class="lh">Templates <span class="count">{templates.length}</span></h2>
						<button type="button" class="btn quiet small" onclick={addTemplate}>Add a template</button>
					</div>
					<ul>
						{#each templates as x, i (x.id || `new-${i}`)}
							<li>
								<button type="button" class="pick" aria-current={i === sel ? 'true' : undefined} onclick={() => (sel = i)}>
									<span class="pname">{x.name || 'New template'}</span>
									<span class="pmeta">{x.kind === 'brochure' ? 'Brochure' : 'Email'} · {x.active ? 'In use' : 'Switched off'}</span>
								</button>
							</li>
						{:else}
							<li class="pmeta">No templates yet.</li>
						{/each}
					</ul>
				</nav>
				{#if t}
					<fieldset class="template" data-testid="email-template-row">
						<legend>{t.name || 'New template'}</legend>
						<label class="check"><input type="checkbox" class="switch" role="switch" bind:checked={t.active} /> In use</label>
						{#if t.kind === 'email'}
							<!-- One per studio: ticking it unticks the others when saved (CRM feedback, 14 Dec). -->
							<label class="check"
								><input
									type="checkbox"
									checked={!!t.for_follow_ups}
									onchange={(e) => {
										const on = e.currentTarget.checked;
										for (const o of templates) if (o !== t) o.for_follow_ups = false;
										t.for_follow_ups = on;
									}}
									data-testid="template-follow-up"
								/> Use for follow-ups</label
							>
						{/if}
						<p class="hint">{t.active ? 'Reps can pick it.' : 'Reps cannot pick it while this is off.'}</p>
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
						<div class="write">
							<div class="fields">
								<Field label="Subject" width="full">
									{#snippet children(a)}<input class="input" type="text" maxlength="300" bind:value={t.subject} bind:this={subjectEl} onfocus={() => (last = 'subject')} {...a.input} />{/snippet}
								</Field>
								<Field label="Message" width="full">
									{#snippet children(a)}<textarea class="input" rows="8" bind:value={t.body} bind:this={bodyEl} onfocus={() => (last = 'body')} {...a.input}></textarea>{/snippet}
								</Field>
								<div class="inserts" role="group" aria-label="Insert into {t.name || 'this template'}">
									<span class="lbl">Insert at the cursor in the box you last clicked:</span>
									{#each INSERTS as ins (ins.code)}
										<button type="button" class="btn quiet small" onclick={() => void insert(ins.code)} data-testid="insert-{ins.label.toLowerCase().replace(' ', '-')}">{ins.label}</button>
									{/each}
								</div>
								<p class="hint">{'{{first_name|there}}'} means the first name, or “there” when we do not have one. {'{{company}}'} and {'{{rep_name}}'} are filled in the same way. Leave them as they are.</p>
							</div>
							<div class="preview" data-testid="email-preview">
								<p class="lbl">Preview for Anita at Brightleaf Appliances, from {me}</p>
								<p class="subject">{fillSample(t.subject, sample) || 'No subject yet'}</p>
								<p class="msg">{fillSample(t.body, sample) || 'No message yet'}</p>
							</div>
						</div>
						{#if t.kind === 'brochure'}
							<Field label="Link" optional hint="Added under the message. Use it with or without a PDF.">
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
					</fieldset>
				{/if}
			</div>
			<FormMessage {message} />
			<SaveBar {dirty} busy={mutator.busy} {saved} testid="templates-save" />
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
	.hint {
		margin: 0;
		color: var(--text-2);
	}
	.split {
		display: grid;
		grid-template-columns: 14rem minmax(0, 1fr);
		gap: var(--space-5);
		align-items: start;
	}
	.list ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.list-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		margin-bottom: var(--space-2);
	}
	.lh {
		margin: 0;
		font: var(--t-strong);
	}
	.count {
		color: var(--text-2);
		font: var(--t-label);
	}
	.pick {
		display: grid;
		width: 100%;
		min-height: var(--hit);
		padding: var(--space-2) var(--space-3);
		border: 0;
		border-bottom: 1px solid var(--border);
		background: none;
		color: var(--text);
		text-align: start;
		cursor: pointer;
	}
	.pick:hover {
		background: var(--surface-2);
	}
	.pick[aria-current='true'] {
		background: var(--surface-3);
	}
	.pick:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: -2px;
	}
	.pname {
		color: var(--text-strong);
		font: var(--t-strong);
	}
	.pmeta {
		color: var(--text-2);
		font: var(--t-label);
	}
	/* The preview sits beside the boxes while typing, under them on a phone. */
	.write {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
		gap: var(--space-4);
		align-items: start;
	}
	.fields {
		display: grid;
		gap: var(--space-3);
	}
	.preview {
		position: sticky;
		top: var(--space-4);
	}
	@media (max-width: 899px) {
		.split,
		.write {
			grid-template-columns: minmax(0, 1fr);
		}
		.preview {
			position: static;
		}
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
	.inserts {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.lbl {
		margin: 0;
		color: var(--text-2);
		font: var(--t-label);
	}
	.preview {
		display: grid;
		gap: var(--space-1);
		padding: var(--space-3);
		background: var(--surface-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
	}
	.preview p {
		margin: 0;
	}
	.preview .subject {
		color: var(--text-strong);
		font: var(--t-strong);
	}
	.preview .msg {
		white-space: pre-wrap;
		overflow-wrap: anywhere;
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
