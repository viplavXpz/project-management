<script lang="ts">
	/**
	 * Settings > Sales > Email templates (`/settings/sales/email`, holders of `sales.settings`):
	 * the email templates and their files. The brochure is the template named "Brochure" with its
	 * PDF (17 Dec 2026: there is no separate brochure any more). The person's own Google connection
	 * is on Settings > You > Email and calendar (`GoogleConnection.svelte`).
	 *
	 * A list page, laid out like the WhatsApp templates (UI review 2.3): each template is a row
	 * ("Offered?": Offered or Not offered, words that stand alone on a phone), Edit opens a panel beside the list and its "Save template"
	 * saves that template at once; the row menu switches it on or off and picks the follow-up
	 * template at once. No page-wide Save bar. Codes show as chips ("First name") in the editors
	 * (`CodeEditor`), stored as `{{first_name|there}}` like the WhatsApp ones; a preview shows the
	 * template for a sample person. A template is never deleted, only switched off (the server).
	 * Files are added and removed in the panel at once (a new template is saved first, and its
	 * panel stays open for them).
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
	import AddLink from './AddLink.svelte';
	import LinkedText from './LinkedText.svelte';
	import { linkProblem } from './links';
	import { templateMarketLabel, templateMarketOptions, type TemplateMarket } from '../market';
	import { templateInUse } from '../other-market';
	import { ACCEPT, UPLOAD_MESSAGES, fileHref, fileLabel, fileProblem } from './files';
	import { INSERTS, SAMPLE, codesWithoutFallback, fillSample, normalizeCodes } from './template-codes';
	import type { TemplateFile, TemplateRow } from './types';

	const MESSAGE_HINT = 'A code with no value for a lead stops the email unless it has a fallback, like {{company|your company}}.';

	let templates = $state<TemplateRow[]>([]);
	let loaded = $state(false);
	let failed = $state(false);
	const mutator = createMutator();

	// The panel: a copy of one template (or a new one: `at` = -1) until it is saved.
	let at = $state<number | null>(null);
	let draft = $state<TemplateRow>(blank());
	let before = '';
	let message = $state('');
	/** The server's refusal of the market chosen (the follow-up or a reminder uses the template). */
	let marketError = $state('');
	let attempt = $state(0);

	const open = $derived(at !== null);
	const dirty = $derived(open && JSON.stringify(editable(draft)) !== before);
	const me = $derived(page.data.me?.display_name ?? 'you');
	const sample = $derived(SAMPLE(me));
	/** The codes of this template with no fallback (a cheap check: they are fine, but a lead with
	 *  nothing for one cannot be emailed with it). */
	const bare = $derived(codesWithoutFallback(draft.subject, draft.body));
	/** A link that would stop an email made from this template. */
	const badLink = $derived(linkProblem(draft.body));
	const canEdit = $derived(!!page.data.me?.sales_caps?.includes('sales.settings') && !page.data.me?.preview_of);

	// The insert chips write into the box the person was last in (the message unless it was the
	// subject), where the caret was.
	let subjectEd = $state<ReturnType<typeof CodeEditor>>();
	let bodyEd = $state<ReturnType<typeof CodeEditor>>();
	let last = $state<'subject' | 'body'>('body');

	function blank(): TemplateRow {
		return { id: '', name: '', subject: '', body: '', active: true, files: [], for_follow_ups: false, market: 'both' };
	}

	/** What the panel can change (the files are saved on their own, at once). */
	function editable(t: TemplateRow) {
		const { files: _f, ...rest } = $state.snapshot(t) as TemplateRow;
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
		marketError = '';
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
		return null;
	}

	/** One template to the server, saved at once; the list comes back. The saved row, or null. */
	async function put(t: TemplateRow, done: string): Promise<{ row: TemplateRow | null; error: string; inUse?: string }> {
		const body = {
			templates: [
				{
					...(t.id ? { id: t.id } : {}),
					name: t.name.trim(),
					subject: t.subject,
					body: t.body,
					active: t.active,
					for_follow_ups: !!t.for_follow_ups,
					market: t.market ?? 'both'
				}
			]
		};
		const r = await mutator.run<TemplateRow[]>(() => sendJson(fetch, 'PUT', '/api/sales/email/templates', body), {
			done,
			invalidate: false,
			messages: {
				invalid_template: 'Each template needs a name.',
				name_taken: 'Another template has this name.'
			},
			onOk: (data) => {
				if (data) templates = tidy(data);
			}
		});
		if (r.status !== 'ok') {
			const inUse = r.status === 'error' ? await templateInUse(r.res) : null;
			return inUse ? { row: null, error: '', inUse } : { row: null, error: messageOf(r) };
		}
		const row = templates.find((x) => (t.id ? x.id === t.id : x.name === t.name.trim())) ?? null;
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
		marketError = '';
		const { row, error, inUse } = await put($state.snapshot(draft) as TemplateRow, 'Saved');
		if (inUse) {
			marketError = inUse;
			return;
		}
		if (error) {
			message = error;
			attempt++;
			return;
		}
		// A new template stays open, so its files can be added now that it exists.
		if (isNew && row) {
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
		if (!t.for_follow_ups) entries.push({ label: 'Use for follow-ups', onselect: () => void useForFollowUps(i) });
		entries.push({ type: 'separator' });
		entries.push(t.active ? { label: 'Stop offering', onselect: () => void setActive(i, false) } : { label: 'Offer it again', onselect: () => void setActive(i, true) });
		return entries;
	}

	function kindLine(t: TemplateRow): string {
		const files = t.files.length === 0 ? '' : t.files.length === 1 ? t.files[0].file_name : `${t.files.length} files`;
		const market = t.market && t.market !== 'both' ? templateMarketLabel(t.market) : '';
		return ['Email', market, files, t.for_follow_ups ? 'used for follow-ups' : ''].filter(Boolean).join(' · ');
	}

	/** Each chosen file to the template, one after the other; a refused one says why. */
	async function upload(input: HTMLInputElement) {
		const chosen = [...(input.files ?? [])];
		input.value = '';
		const id = draft.id;
		if (!id) return;
		for (const file of chosen) {
			const wrong = fileProblem(file, draft.files);
			if (wrong) {
				toast(wrong, 'error');
				return;
			}
			const r = await mutator.run<TemplateRow>(
				() =>
					api(fetch, `/api/sales/email/templates/${id}/files?file_name=${encodeURIComponent(file.name)}`, {
						method: 'POST',
						headers: { 'content-type': file.type || 'application/octet-stream' },
						body: file
					}),
				{ done: `${file.name} added`, invalidate: false, messages: UPLOAD_MESSAGES, onOk: (data) => { if (data) filesNow(id, data.files); } }
			);
			if (r.status === 'error') {
				toast(messageOf(r), 'error');
				return;
			}
		}
	}

	async function removeFile(f: TemplateFile) {
		// Asked first (UX round 2, no. 13): one press removed the file.
		const ok = await confirmAction({ title: `Remove ${f.file_name}?`, body: 'Emails sent with this template no longer carry it. Add it again to put it back.', confirmLabel: 'Remove file', cancelLabel: 'Keep it', danger: true });
		if (!ok) return;
		const id = draft.id;
		const r = await mutator.run<TemplateRow>(() => sendJson(fetch, 'DELETE', `/api/sales/email/templates/${id}/files/${f.id}`), {
			done: `${f.file_name} removed`,
			invalidate: false,
			onOk: (data) => {
				if (data) filesNow(id, data.files);
			}
		});
		if (r.status === 'error') toast(messageOf(r), 'error');
	}

	/** The files the server says the template has now, in the panel and the list. */
	function filesNow(id: string, files: TemplateFile[]) {
		if (draft.id === id) draft.files = files;
		const row = templates.find((x) => x.id === id);
		if (row) row.files = files;
	}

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
			columns={{ name: 'Name', detail: 'Files, and what it says', status: 'Offered?', menu: true, statusWidth: '9rem' }}
			testid="email-template-list"
		>
			{#snippet side()}<button type="button" class="btn quiet small" onclick={() => openAt(-1)} data-testid="email-add">Add a template</button>{/snippet}
			{#snippet empty()}<EmptyState line="No templates yet. Add one to let the team send it from the lead page's Email." />{/snippet}
			{#each templates as t, i (t.id)}
				<ListRow name={t.name} onopen={() => openAt(i)} selected={at === i} statusWidth="9rem" menu={menuFor(t, i)} testid="email-template-row">
					{#snippet detail()}
						<span class="two"><span>{kindLine(t)}</span>{#if firstLine(t.subject || t.body)}<span class="says"><CodeText text={firstLine(t.subject || t.body)} links={!t.subject} /></span>{/if}</span>
					{/snippet}
					{#snippet status()}{#if t.active}<span class="yes">Offered</span>{:else}<Status kind="neutral" text="Not offered" />{/if}{/snippet}
				</ListRow>
			{/each}
		</List>
	{/if}
</section>

<SidePanel key={at === null ? null : String(at)} title={at === -1 ? 'Add a template' : `Edit ${draft.name || 'template'}`} onclose={() => void close()} testid="email-panel">
	<form id="email-template-form" class="ui-form panel" onsubmit={saveTemplate} novalidate>
		<FormMessage {message} {attempt} />
		<Field label="Name">
			{#snippet children(a)}<input class="input" type="text" maxlength="120" bind:value={draft.name} {...a.input} data-testid="email-name" />{/snippet}
		</Field>
		<Field label="For" error={marketError || undefined}>
			{#snippet children(a)}<Select value={draft.market ?? 'both'} options={templateMarketOptions()} onValueChange={(v) => ((draft.market = v as TemplateMarket), (marketError = ''))} {...a.kit} testid="email-market" />{/snippet}
		</Field>
		<Field label="Subject" width="full">
			{#snippet children(a)}<CodeEditor bind:this={subjectEd} bind:value={draft.subject} label="Subject" multiline={false} maxlength={300} onfocus={() => (last = 'subject')} {...a.input} testid="email-subject" />{/snippet}
		</Field>
		<Field label="Message" hint={MESSAGE_HINT} width="full">
			{#snippet children(a)}<CodeEditor bind:this={bodyEd} bind:value={draft.body} label="Message" rows={8} onfocus={() => (last = 'body')} {...a.input} testid="email-body" />{/snippet}
		</Field>
		<AddLink selection={() => bodyEd?.selected() ?? ''} oninsert={(link) => bodyEd?.insert(link)} />
		{#if badLink}
			<p class="muted" role="status" data-testid="email-bad-link">{badLink}</p>
		{/if}
		<CodeInserts codes={INSERTS} label="Insert into the {last === 'subject' ? 'subject' : 'message'}" oninsert={(code) => (last === 'subject' ? subjectEd : bodyEd)?.insert(code)} />
		{#if bare.length > 0}
			<p class="muted" data-testid="email-no-fallback">
				No fallback for {bare.map((b) => b.label).join(', ')}. An email to a lead with no value for {bare.length === 1 ? 'it' : 'one of them'} cannot be sent until it is filled in.
			</p>
		{/if}
		<div class="preview" data-testid="email-preview">
			<p class="lbl">Preview for Anita at Brightleaf Appliances, from {me}</p>
			<p class="subject">{fillSample(draft.subject, sample) || 'No subject yet'}</p>
			<p class="msg">{#if draft.body}<LinkedText text={fillSample(draft.body, sample)} />{:else}No message yet{/if}</p>
		</div>
		<div class="files" role="group" aria-label="Files sent with it" data-testid="template-files">
			<p class="lbl">Files sent with it</p>
			{#if !draft.id}
				<p class="muted">Save the template first, then add its files.</p>
			{:else}
				{#if draft.files.length === 0}
					<p class="muted">No files. Add a PDF such as the brochure, a Word, Excel or PowerPoint file, or a picture.</p>
				{:else}
					<ul>
						{#each draft.files as f (f.id)}
							<li data-testid="template-file">
								<a href={fileHref(draft.id, f.id)} target="_blank" rel="noopener noreferrer">{fileLabel(f)}</a>
								<button type="button" class="btn text small" aria-label="Remove {f.file_name}" onclick={() => void removeFile(f)} data-testid="template-file-remove">Remove</button>
							</li>
						{/each}
					</ul>
				{/if}
				<label class="btn quiet add">
					Add files
					<input class="visually-hidden" type="file" multiple accept={ACCEPT} onchange={(e) => upload(e.currentTarget)} data-testid="template-file-input" />
				</label>
				<p class="muted">Up to 15 MB a file and 17 MB together: Gmail's limit for one email.</p>
			{/if}
		</div>
		<label class="check"><input type="checkbox" class="switch" role="switch" bind:checked={draft.active} data-testid="email-active" /> The team can send it</label>
		<!-- One per studio: ticking it unticks the others when saved (CRM feedback, 14 Dec). -->
		<label class="check"><input type="checkbox" bind:checked={draft.for_follow_ups} data-testid="template-follow-up" /> Use for follow-ups</label>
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
	.files {
		display: grid;
		gap: var(--space-2);
		justify-items: start;
	}
	.files ul {
		margin: 0;
		padding: 0;
		list-style: none;
		display: grid;
		gap: var(--space-1);
	}
	.files li {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		overflow-wrap: anywhere;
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
