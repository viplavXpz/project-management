<script lang="ts">
	/**
	 * Sales settings, WhatsApp section (design §8.4): the templates the team may send, and how the
	 * number is doing. A template must already be approved by WhatsApp: the name here is its exact
	 * name there. Only the sales lead reaches this (the settings page).
	 *
	 * UI redesign (review finding 11): each template is a row (what the team sees, its language by
	 * name, "The team can send it") and pressing it opens an edit panel beside the list, like the
	 * statuses. The panel's "Save template" saves the whole list in one request, as before.
	 *
	 * "What it says" uses the same codes and chips as email templates (UI review 2.3), and the
	 * "Offered?" column says Yes or Not offered (7.10).
	 */
	import { onMount } from 'svelte';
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
	import { useUnsaved } from '$lib/ui/unsaved.svelte';
	import { templateMarketOptions, type TemplateMarket } from '../market';
	import { templateInUse } from '../other-market';
	import CodeEditor from '../google/CodeEditor.svelte';
	import CodeInserts from '../google/CodeInserts.svelte';
	import CodeText from '../google/CodeText.svelte';
	import { CODE_LABEL, WHATSAPP_CODE_NAMES, codeText, type Code } from '../google/template-codes';
	import { blankTemplate, FIELD_LABEL, FIELDS, firstLine, healthAdvice, healthLine, healthWarns, isReminderTemplate, languageOptions, rowDetail, templateProblem } from './settings';
	import type { NumberHealth, WaTemplate, WaTemplates } from './types';

	let templates = $state<WaTemplate[]>([]);
	let health = $state<NumberHealth>({ rating: null, checked_at: null });
	let loaded = $state(false);
	let failed = $state(false);
	let saving = $state(false);

	// The panel: a copy of one template (or a new one: `at` = -1) until it is saved.
	let at = $state<number | null>(null);
	let draft = $state<WaTemplate>(blankTemplate());
	let before = '';
	let message = $state('');
	/** The server's refusal of the market chosen (the follow-up uses the template). */
	let marketError = $state('');
	let attempt = $state(0);
	let says = $state<ReturnType<typeof CodeEditor>>();
	/** WhatsApp fills an empty field itself ("there", "your company", "the team"): no fallback. */
	const WA_INSERTS = WHATSAPP_CODE_NAMES.map((c) => ({ label: CODE_LABEL[c as Code], code: codeText(c) }));

	const open = $derived(at !== null);
	const problem = $derived(open ? templateProblem(draft, at === -1 ? [...templates, draft] : templates.map((t, i) => (i === at ? draft : t))) : null);
	const dirty = $derived(open && JSON.stringify($state.snapshot(draft)) !== before);
	// Lane E hook-up (1.1): a template being written asks before a link, Back or a reload loses it.
	useUnsaved(() => dirty, 'The template you are editing is not saved yet.');

	async function load() {
		try {
			const res = await api(fetch, '/api/sales/whatsapp/templates');
			if (!res.ok) throw new Error('templates');
			const t = (await res.json()) as WaTemplates;
			templates = t.templates;
			health = t.number_health;
			failed = false;
		} catch {
			failed = true;
		} finally {
			loaded = true;
		}
	}

	onMount(() => void load());

	function openAt(i: number) {
		draft = $state.snapshot(i === -1 ? blankTemplate() : templates[i]) as WaTemplate;
		before = JSON.stringify(draft);
		message = '';
		marketError = '';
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

	function addField() {
		if (draft.params.length >= 8) return;
		draft.params = [...draft.params, 'first_name'];
		if (draft.param_names.length) draft.param_names = [...draft.param_names, ''];
	}

	function removeField(i: number) {
		draft.params = draft.params.filter((_, j) => j !== i);
		draft.param_names = draft.param_names.filter((_, j) => j !== i);
	}

	function named(on: boolean) {
		draft.param_names = on ? draft.params.map(() => '') : [];
	}

	/** The whole list goes to the server in one request. True when it was saved. */
	async function put(next: WaTemplate[], done: string): Promise<boolean> {
		if (saving) return false;
		saving = true;
		try {
			const res = await sendJson(fetch, 'PUT', '/api/sales/whatsapp/templates', { templates: next });
			// Narrowed to one market while the follow-up uses it: said beside the market choice.
			const inUse = await templateInUse(res);
			if (inUse) {
				marketError = inUse;
				return false;
			}
			if (!res.ok) throw new Error('save');
			const t = (await res.json()) as WaTemplates;
			templates = t.templates;
			health = t.number_health;
			toast(done);
			return true;
		} catch {
			toast('We could not save the templates. Try again.', 'error');
			return false;
		} finally {
			saving = false;
		}
	}

	async function saveTemplate(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		marketError = '';
		if (problem) {
			message = problem;
			attempt++;
			return;
		}
		const copy = $state.snapshot(draft) as WaTemplate;
		const next = at === -1 ? [...templates, copy] : templates.map((t, i) => (i === at ? copy : t));
		if (await put(next, 'Saved')) at = null;
	}

	async function remove(i: number) {
		const t = templates[i];
		const ok = await confirmAction({
			title: `Remove ${t.label || t.name}?`,
			body: 'The team can no longer send it. Messages already sent stay in their history.',
			confirmLabel: 'Remove',
			cancelLabel: 'Keep it',
			danger: true
		});
		if (!ok) return;
		await put(templates.filter((_, j) => j !== i), 'Template removed');
	}
</script>

<section class="wa-settings" aria-label="WhatsApp" data-testid="wa-settings">
	<p class="health" class:warn={healthWarns(health)} role="status" data-testid="wa-health">
		<span class="mark" aria-hidden="true">{healthWarns(health) ? '!' : health.rating === 'GREEN' ? '✓' : '–'}</span>
		<span>{healthLine(health)}{#if healthAdvice(health)} {healthAdvice(health)}{/if}</span>
	</p>

	{#if !loaded}
		<p class="muted" role="status">Loading…</p>
	{:else if failed}
		<p class="muted" role="alert">We could not load the templates. <button type="button" class="btn text small" onclick={load}>Try again</button></p>
	{:else}
		<p class="muted">Templates are written and approved in WhatsApp first. Add one here with its name exactly as WhatsApp has it, letter for letter, to let the team send it.</p>
		<List
			label="Templates"
			count={templates.length}
			columns={{ name: 'What the team sees', detail: 'Language, and what it fills in', status: 'Offered?', menu: true, statusWidth: '9rem' }}
			testid="wa-templates"
		>
			{#snippet side()}<button type="button" class="btn quiet small" onclick={() => openAt(-1)} data-testid="wa-add">Add a template</button>{/snippet}
			{#snippet empty()}<EmptyState line="No templates yet. Add one to let the team start a WhatsApp conversation." />{/snippet}
			{#each templates as t, i (t.name + i)}
				<ListRow
					name={t.label || t.name}
					onopen={() => openAt(i)}
					selected={at === i}
					statusWidth="9rem"
					menu={[{ label: 'Edit…', onselect: () => openAt(i) }, { type: 'separator' }, { label: 'Remove…', danger: true, onselect: () => void remove(i) }]}
					testid="wa-template-row"
				>
					{#snippet detail()}
						<span class="two"><span>{rowDetail(t)}</span>{#if firstLine(t.preview)}<span class="says"><CodeText text={firstLine(t.preview)} codes={WHATSAPP_CODE_NAMES} /></span>{/if}</span>
					{/snippet}
					<!-- One look for every answer in the column: the kit's Status (round 4, ui no. 20). -->
					{#snippet status()}{#if t.active}<Status kind="done" text={isReminderTemplate(t) ? 'Sends reminders' : 'Offered'} />{:else}<Status kind="neutral" text={isReminderTemplate(t) ? 'Awaiting approval' : 'Not offered'} />{/if}{/snippet}
				</ListRow>
			{/each}
		</List>
	{/if}
</section>

<SidePanel key={at === null ? null : String(at)} title={at === -1 ? 'Add a template' : `Edit ${draft.label || draft.name || 'template'}`} onclose={() => void close()} testid="wa-panel">
	<form id="wa-template-form" class="ui-form panel" onsubmit={saveTemplate} novalidate>
		<FormMessage {message} {attempt} />
		<Field label="Name in WhatsApp" hint="The name WhatsApp approved, exactly as it is there, character for character: lower-case letters, digits and underscores.">
			{#snippet children(a)}<input class="input" bind:value={draft.name} autocomplete="off" {...a.input} data-testid="wa-name" />{/snippet}
		</Field>
		<Field label="Language">
			{#snippet children(a)}<Select value={draft.language} options={languageOptions(draft.language)} onValueChange={(v) => (draft.language = v)} {...a.kit} testid="wa-language" />{/snippet}
		</Field>
		<Field label="What the team sees">
			{#snippet children(a)}<input class="input" bind:value={draft.label} {...a.input} data-testid="wa-label" />{/snippet}
		</Field>
		<Field label="For" error={marketError || undefined}>
			{#snippet children(a)}<Select value={draft.market ?? 'both'} options={templateMarketOptions()} onValueChange={(v) => ((draft.market = v as TemplateMarket), (marketError = ''))} {...a.kit} testid="wa-market" />{/snippet}
		</Field>
		<Field label="What it says" hint="For the team's eyes: the wording WhatsApp approved. An empty first name is sent as “there”." width="full">
			{#snippet children(a)}<CodeEditor bind:this={says} bind:value={draft.preview} label="What it says" rows={3} maxlength={1024} codes={WHATSAPP_CODE_NAMES} {...a.input} testid="wa-preview" />{/snippet}
		</Field>
		<CodeInserts codes={WA_INSERTS} label="Insert into what it says" oninsert={(code) => says?.insert(code)} />
		<fieldset class="fields">
			<legend>Fields, in order</legend>
			{#each draft.params as _p, j (j)}
				<div class="field">
					<div class="pick">
						<Select label={`Field ${j + 1}`} bind:value={draft.params[j]} options={FIELDS.map((f) => ({ value: f, label: FIELD_LABEL[f] }))} />
					</div>
					{#if draft.param_names.length}
						<input class="input" aria-label={`WhatsApp name of field ${j + 1}`} placeholder="Name in WhatsApp" bind:value={draft.param_names[j]} />
					{/if}
					<button type="button" class="btn text small" onclick={() => removeField(j)}>Remove field {j + 1}</button>
				</div>
			{/each}
			<div class="field">
				<button type="button" class="btn quiet small" onclick={addField} disabled={draft.params.length >= 8}>Add a field</button>
			</div>
			<label class="check"><input type="checkbox" class="switch" role="switch" checked={draft.param_names.length > 0} onchange={(e) => named(e.currentTarget.checked)} /> The template names its fields</label>
		</fieldset>
		<label class="check"><input type="checkbox" class="switch" role="switch" bind:checked={draft.active} data-testid="wa-active" /> {isReminderTemplate(draft) ? 'WhatsApp has approved it: send meeting reminders with it' : 'The team can send it'}</label>
	</form>
	{#snippet footer()}
		<button type="button" class="btn quiet" onclick={() => void close()}>Cancel</button>
		<button type="submit" form="wa-template-form" class="btn" aria-disabled={saving ? 'true' : undefined} data-testid="wa-settings-save">{saving ? 'Saving…' : 'Save template'}</button>
	{/snippet}
</SidePanel>

<style>
	.wa-settings {
		display: grid;
		gap: var(--space-3);
	}
	p {
		margin: 0;
	}
	.muted {
		color: var(--text-2);
	}
	.health {
		display: flex;
		gap: var(--space-2);
		align-items: baseline;
	}
	.mark {
		font-weight: 700;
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
	.warn {
		color: var(--warning);
	}
	.panel {
		display: grid;
		gap: var(--space-3);
	}
	.fields {
		display: grid;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		border: 0;
	}
	.fields legend {
		padding: 0;
		margin-bottom: var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
	.pick {
		min-width: 10rem;
	}
	.field {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
</style>
