<script lang="ts">
	/**
	 * Settings > Sales > Email templates (`/settings/sales/email`, holders of `sales.settings`):
	 * the email and brochure templates with the brochure file. The person's own Google connection
	 * is on Settings > You > Email and calendar (`GoogleConnection.svelte`).
	 *
	 * A list page, laid out like the WhatsApp templates (UI review 2.3): each template is a row
	 * ("Offered?" Yes or Not offered), Edit opens a panel beside the list and its "Save template"
	 * saves that template at once; the row menu switches it on or off and picks the follow-up
	 * template at once. No page-wide Save bar. Codes show as chips ("First name") in the editors
	 * (`CodeEditor`), stored as `{{first_name|there}}` like the WhatsApp ones; a preview shows the
	 * template for a sample person. A template is never deleted, only switched off (the server).
	 */
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Select from '$lib/ui/Select.svelte';
	import SidePanel from '$lib/ui/SidePanel.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import CodeEditor from './CodeEditor.svelte';
	import CodeInserts from './CodeInserts.svelte';
	import CodeText from './CodeText.svelte';
	import { INSERTS, SAMPLE, fillSample, normalizeCodes } from './template-codes';
	import type { TemplateRow } from './types';

	const KINDS = [
		{ value: 'email', label: 'Email' },
		{ value: 'brochure', label: 'Brochure' }
	];

	const MAX_PDF = 15 * 1024 * 1024;

	let templates = $state<TemplateRow[]>([]);
	let loaded = $state(false);
	let failed = $state(false);
	const mutator = createMutator();

	// The panel: a copy of one template (or a new one: `at` = -1) until it is saved.
	let at = $state<number | null>(null);
	let draft = $state<TemplateRow>(blank());
	let before = '';
	let message = $state('');
	let attempt = $state(0);

	const open = $derived(at !== null);
	const dirty = $derived(open && JSON.stringify(editable(draft)) !== before);
	const me = $derived(page.data.me?.display_name ?? 'you');
	const sample = $derived(SAMPLE(me));
	const canEdit = $derived(!!page.data.me?.sales_caps?.includes('sales.settings') && !page.data.me?.preview_of);

	// The insert chips write into the box the person was last in (the message unless it was the
	// subject), where the caret was.
	let subjectEd = $state<ReturnType<typeof CodeEditor>>();
	let bodyEd = $state<ReturnType<typeof CodeEditor>>();
	let last = $state<'subject' | 'body'>('body');

	function blank(): TemplateRow {
		return { id: '', kind: 'email', name: '', subject: '', body: '', link: null, active: true, file: null, for_follow_ups: false };
	}

	/** What the panel can change (the file is saved on its own, at once). */
	function editable(t: TemplateRow) {
		const { file: _f, ...rest } = $state.snapshot(t) as TemplateRow;
		return rest;
	}

	/** Old WhatsApp-style `{first_name}` is read as `{{first_name}}`: one syntax everywhere. */
	function tidy(rows: TemplateRow[]): TemplateRow[] {
		return rows.map((t) => ({ ...t, subject: normalizeCodes(t.subject), body: normalizeCodes(t.body) }));
	}

	async function load() {
		if (!canEdit) {
			loaded = true;
			return;
		}
		try {
			const res = await api(fetch, '/api/sales/email/templates');
			if (!res.ok) throw new Error('templates');
			templates = tidy((await res.json()) as TemplateRow[]);
			failed = false;
		} catch {
			failed = true;
		} finally {
			loaded = true;
		}
	}

	onMount(() => void load());

	function openAt(i: number) {
		draft = $state.snapshot(i === -1 ? blank() : templates[i]) as TemplateRow;
		before = JSON.stringify(editable(draft));
		message = '';
		last = 'body';
		at = i;
	}

	async function close() {
		if (dirty) {
			const ok = await confirmAction({
				title: 'Close without saving?',
				body: 'What you changed in this template is not saved yet.',
				confirmLabel: 'Close without saving',
				cancelLabel: 'Keep editing',
				danger: true
			});
			if (!ok) return;
		}
		at = null;
	}

	function problem(t: TemplateRow): string | null {
		if (!t.name.trim()) return 'Give it a name your team will recognise.';
		if (templates.some((o) => o.id !== t.id && o.name.trim().toLowerCase() === t.name.trim().toLowerCase())) return 'Another template has this name.';
		const link = t.link?.trim();
		if (t.kind === 'brochure' && link && !/^https?:\/\/\S+$/.test(link)) return 'The link must start with https://.';
		return null;
	}

	/** One template to the server, saved at once; the list comes back. The saved row, or null. */
	async function put(t: TemplateRow, done: string): Promise<{ row: TemplateRow | null; error: string }> {
		const body = {
			templates: [
				{
					...(t.id ? { id: t.id } : {}),
					kind: t.kind,
					name: t.name.trim(),
					subject: t.subject,
					body: t.body,
					link: t.link?.trim() ? t.link.trim() : null,
					active: t.active,
					for_follow_ups: !!t.for_follow_ups
				}
			]
		};
		const r = await mutator.run<TemplateRow[]>(() => sendJson(fetch, 'PUT', '/api/sales/email/templates', body), {
			done,
			invalidate: false,
			messages: {
				invalid_template: 'Each template needs a name; a link must start with https://.',
				name_taken: 'Another template has this name.'
			},
			onOk: (data) => {
				if (data) templates = tidy(data);
			}
		});
		if (r.status !== 'ok') return { row: null, error: messageOf(r) };
		const row = templates.find((x) => (t.id ? x.id === t.id : x.kind === t.kind && x.name === t.name.trim())) ?? null;
		return { row, error: '' };
	}

	async function saveTemplate(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		const wrong = problem(draft);
		if (wrong) {
			message = wrong;
			attempt++;
			return;
		}
		const isNew = !draft.id;
		const { row, error } = await put($state.snapshot(draft) as TemplateRow, 'Saved');
		if (error) {
			message = error;
			attempt++;
			return;
		}
		// A new brochure stays open, so its PDF can be added now that it exists.
		if (isNew && row && row.kind === 'brochure') {
			openAt(templates.indexOf(row));
			return;
		}
		at = null;
	}

	async function setActive(i: number, active: boolean) {
		await put({ ...$state.snapshot(templates[i]), active } as TemplateRow, active ? 'Offered to the team' : 'Not offered now');
	}

	async function useForFollowUps(i: number) {
		await put({ ...$state.snapshot(templates[i]), for_follow_ups: true } as TemplateRow, 'Used for follow-ups now');
	}

	function menuFor(t: TemplateRow, i: number): MenuEntry[] {
		const entries: MenuEntry[] = [{ label: 'Edit…', onselect: () => openAt(i) }];
		if (t.kind === 'email' && !t.for_follow_ups) entries.push({ label: 'Use for follow-ups', onselect: () => void useForFollowUps(i) });
		entries.push({ type: 'separator' });
		entries.push(t.active ? { label: 'Stop offering', onselect: () => void setActive(i, false) } : { label: 'Offer it again', onselect: () => void setActive(i, true) });
		return entries;
	}

	function kindLine(t: TemplateRow): string {
		if (t.kind === 'brochure') return ['Brochure', t.file ? t.file.file_name : t.link ? 'a link' : 'no file yet'].join(' · ');
		return t.for_follow_ups ? 'Email · used for follow-ups' : 'Email';
	}

	async function upload(input: HTMLInputElement) {
		const file = input.files?.[0];
		input.value = '';
		const id = draft.id;
		if (!file || !id) return;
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
				api(fetch, `/api/sales/email/templates/${id}/attachment?file_name=${encodeURIComponent(file.name)}`, {
					method: 'POST',
					headers: { 'content-type': 'application/pdf' },
					body: file
				}),
			{
				done: `${file.name} is the brochure file now`,
				invalidate: false,
				messages: { not_a_pdf: 'That file is not a PDF.', too_large: 'The file is larger than 15 MB.' },
				onOk: (data) => {
					if (!data) return;
					if (draft.id === id) draft.file = data.file;
					const row = templates.find((x) => x.id === id);
					if (row) row.file = data.file;
				}
			}
		);
		if (r.status === 'error') toast(messageOf(r), 'error');
	}

	const size = (bytes: number) => (bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`);
	const firstLine = (s: string) => s.split('\n').find((l) => l.trim() !== '')?.trim() ?? '';
</script>

<section id="email" class="settings" aria-label="Email templates" data-testid="email-settings">
	{#if !canEdit}
		<!-- Settings shows this section only to holders of sales.settings. -->
	{:else if !loaded}
		<p class="muted" role="status">Loading…</p>
	{:else if failed}
		<p class="muted" role="alert">We could not load the email templates. <button type="button" class="btn text small" onclick={load}>Try again</button></p>
	{:else}
		<List
			label="Templates"
			count={templates.length}
			columns={{ name: 'Name', detail: 'Kind, and what it says', status: 'Offered?', menu: true, statusWidth: '9rem' }}
			testid="email-template-list"
		>
			{#snippet side()}<button type="button" class="btn quiet small" onclick={() => openAt(-1)} data-testid="email-add">Add a template</button>{/snippet}
			{#snippet empty()}<EmptyState line="No templates yet. Add one to let the team send it from the lead page's Email." />{/snippet}
			{#each templates as t, i (t.id)}
				<ListRow name={t.name} onopen={() => openAt(i)} selected={at === i} statusWidth="9rem" menu={menuFor(t, i)} testid="email-template-row">
					{#snippet detail()}
						<span class="two"><span>{kindLine(t)}</span>{#if firstLine(t.subject || t.body)}<span class="says"><CodeText text={firstLine(t.subject || t.body)} /></span>{/if}</span>
					{/snippet}
					{#snippet status()}{#if t.active}<span class="yes">Yes</span>{:else}<Status kind="neutral" text="Not offered" />{/if}{/snippet}
				</ListRow>
			{/each}
		</List>
	{/if}
</section>

<SidePanel key={at === null ? null : String(at)} title={at === -1 ? 'Add a template' : `Edit ${draft.name || 'template'}`} onclose={() => void close()} testid="email-panel">
	<form id="email-template-form" class="ui-form panel" onsubmit={saveTemplate} novalidate>
		<FormMessage {message} {attempt} />
		{#if !draft.id}
			<Field label="Kind">
				{#snippet children(a)}<Select bind:value={draft.kind} options={KINDS} {...a.kit} />{/snippet}
			</Field>
		{/if}
		<Field label="Name">
			{#snippet children(a)}<input class="input" type="text" maxlength="120" bind:value={draft.name} {...a.input} data-testid="email-name" />{/snippet}
		</Field>
		<Field label="Subject" width="full">
			{#snippet children(a)}<CodeEditor bind:this={subjectEd} bind:value={draft.subject} label="Subject" multiline={false} maxlength={300} onfocus={() => (last = 'subject')} {...a.input} testid="email-subject" />{/snippet}
		</Field>
		<Field label="Message" hint="An empty First name is sent as “there”." width="full">
			{#snippet children(a)}<CodeEditor bind:this={bodyEd} bind:value={draft.body} label="Message" rows={8} onfocus={() => (last = 'body')} {...a.input} testid="email-body" />{/snippet}
		</Field>
		<CodeInserts codes={INSERTS} label="Insert into the {last === 'subject' ? 'subject' : 'message'}" oninsert={(code) => (last === 'subject' ? subjectEd : bodyEd)?.insert(code)} />
		<div class="preview" data-testid="email-preview">
			<p class="lbl">Preview for Anita at Brightleaf Appliances, from {me}</p>
			<p class="subject">{fillSample(draft.subject, sample) || 'No subject yet'}</p>
			<p class="msg">{fillSample(draft.body, sample) || 'No message yet'}</p>
		</div>
		{#if draft.kind === 'brochure'}
			<Field label="Link" optional hint="Added under the message. Use it with or without a PDF.">
				{#snippet children(a)}<input class="input" type="url" bind:value={draft.link} {...a.input} />{/snippet}
			</Field>
			{#if draft.id}
				<div class="file">
					<span>{draft.file ? `File: ${draft.file.file_name} (${size(draft.file.bytes)})` : 'No file yet'}</span>
					<label class="btn quiet">
						{draft.file ? 'Replace the PDF' : 'Add a PDF'}
						<input class="visually-hidden" type="file" accept="application/pdf" onchange={(e) => upload(e.currentTarget)} data-testid="brochure-file" />
					</label>
				</div>
			{/if}
		{/if}
		<label class="check"><input type="checkbox" class="switch" role="switch" bind:checked={draft.active} data-testid="email-active" /> The team can send it</label>
		{#if draft.kind === 'email'}
			<!-- One per studio: ticking it unticks the others when saved (CRM feedback, 14 Dec). -->
			<label class="check"><input type="checkbox" bind:checked={draft.for_follow_ups} data-testid="template-follow-up" /> Use for follow-ups</label>
		{/if}
	</form>
	{#snippet footer()}
		<button type="button" class="btn quiet" onclick={() => void close()}>Cancel</button>
		<button type="submit" form="email-template-form" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} data-testid="templates-save">{mutator.busy ? 'Saving…' : 'Save template'}</button>
	{/snippet}
</SidePanel>

<style>
	.settings {
		display: grid;
		gap: var(--space-3);
		margin-top: 0;
	}
	p {
		margin: 0;
	}
	.muted {
		color: var(--text-2);
	}
	.two {
		display: grid;
		gap: 2px;
		min-width: 0;
	}
	.says {
		color: var(--text-2);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.yes {
		color: var(--text-2);
	}
	.panel {
		display: grid;
		gap: var(--space-3);
	}
	.lbl {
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
</style>
