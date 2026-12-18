<!--
	New project (AI helper plan, Phase 2, the owner's Option A): one page. The three things asked
	for come first (company, name, delivery date); under them the plan shows itself as it will be
	made: the template, the dated milestones with their people, the people at the client, and the
	settings, all prefilled with the studio's usual and said to be. Problems and suggestions stand
	next to what they are about. "Company, name, date, Create" is still all it takes.

	The whole screen is one draft (`DraftEditor`), so it can start from any draft: Phase 3's
	"Describe the project" fills the same one.
-->
<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { postJson } from '$lib/api/client';
	import { companyLabel, matchCompany, type CompanyItem } from '$lib/companies/list';
	import { istToday, rowDay } from '$lib/format';
	import { formatBytes } from '$lib/media/format';
	import { keepBrief } from '$lib/studio/pending-brief';
	import { acceptFor } from '$lib/upload/plan';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import SuggestInput from '$lib/ui/SuggestInput.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import ClientPeople from './ClientPeople.svelte';
	import HelperMark from './HelperMark.svelte';
	import { noteText } from './helper';
	import PlanRows from './PlanRows.svelte';
	import SettingsPart from './SettingsPart.svelte';
	import { accept, changedFrom, issueText, planEdited, requestOf, setTemplate, stillNeeded, suggestionLabel, type DraftCreated, type DraftIssue, type DraftSuggestion } from './draft';
	import type { DraftEditor } from './editor.svelte';

	interface Template {
		id: string;
		name: string;
	}

	let {
		editor,
		companies,
		templates,
		holidays,
		can
	}: {
		editor: DraftEditor;
		companies: CompanyItem[];
		templates: Template[];
		holidays: string[];
		can: { invite: boolean; assign: boolean; editPlan: boolean; share: boolean };
	} = $props();

	const mutator = useMutator();
	const today = istToday();
	const preview = $derived(editor.preview);
	const draft = $derived(editor.draft);

	// Disabled until interactive: a native submit would put what was typed into the address.
	let ready = $state(false);
	onMount(() => {
		ready = true;
		// The page came without its preview (the server was slow or down): ask again.
		if (!editor.preview) void editor.refresh();
		return () => editor.destroy();
	});

	// ---- the company: typed or picked; a known one goes by its id
	const nameOfCompany = (id: string | null | undefined) => {
		const c = companies.find((x) => x.id === id);
		return c ? companyLabel(c) : '';
	};
	// svelte-ignore state_referenced_locally
	let companyText = $state(editor.draft.company?.id ? nameOfCompany(editor.draft.company.id) || (editor.draft.company.name ?? '') : (editor.draft.company?.name ?? ''));
	const known = $derived(matchCompany(companies, companyText));
	// Typed or picked from the list, the draft follows the field (a known company by its id).
	let synced = untrack(() => companyText);
	// Another draft loaded (Phase 3's described project): the field shows its company, never the last one's.
	let loaded = untrack(() => editor.loads);
	$effect(() => {
		const loads = editor.loads;
		if (loads === loaded) return;
		loaded = loads;
		untrack(() => {
			const c = editor.draft.company;
			companyText = synced = c?.id ? nameOfCompany(c.id) || (c.name ?? '') : (c?.name ?? '');
			tried = false;
			message = '';
			files = [];
		});
	});
	// The helper changed this draft in place: the field follows its company, and what is typed stays typed.
	let adopted = untrack(() => editor.adopted);
	$effect(() => {
		if (editor.adopted === adopted) return;
		adopted = editor.adopted;
		untrack(() => {
			const c = editor.draft.company;
			const name = c?.id ? nameOfCompany(c.id) || (c.name ?? '') : (c?.name ?? '');
			if (name.trim().toLowerCase() !== companyText.trim().toLowerCase()) companyText = synced = name;
			message = '';
		});
	});
	$effect(() => {
		const text = companyText;
		if (text === synced) return;
		synced = text;
		const k = matchCompany(companies, text);
		const company = k ? { id: k.id } : text.trim() ? { name: text.trim() } : null;
		untrack(() => editor.change({ ...editor.draft, company }, { typing: true }));
	});
	const companyStatus = $derived.by(() => {
		const t = companyText.trim();
		if (!t) return '';
		if (known) return known.client_since ? `Existing client: ${known.name}` : `${known.name} is a prospect: it becomes a client when you create the project`;
		const p = preview?.company;
		if (p && p.name.toLowerCase() === t.toLowerCase() && p.status !== 'new') {
			return p.status === 'client' ? `Existing client: ${p.name}` : `${p.name} is a prospect: it becomes a client when you create the project`;
		}
		return `New client: ${t} will be created`;
	});

	function take(s: DraftSuggestion) {
		if (s.code === 'use_company' && s.company_id) {
			// The field shows the company taken; the draft already names it by its id.
			companyText = synced = nameOfCompany(s.company_id) || (s.name ?? companyText);
		}
		editor.change(accept(editor.draft, s, preview));
	}

	// ---- what is wrong, where it is
	const missing = $derived(stillNeeded(draft));
	let tried = $state(false);
	let message = $state('');
	// What is required is judged here, on the draft as typed: the preview may be a key behind.
	const shown = (list: DraftIssue[]) => list.filter((x) => x.code !== 'required' && issueText(x, today) !== '');
	const required = (field: string): DraftIssue | undefined => (tried ? { code: 'required', field, blocking: true } : undefined);
	// What the helper could not use, in words (only those that say something to the person).
	const helperNotes = $derived([...new Set((editor.helper?.notes ?? []).map(noteText).filter(Boolean))]);
	const firstBlocking = (field: string) => {
		const blank = field === 'company' ? missing.includes('a client') : field === 'name' ? missing.includes('a project name') : missing.includes('a delivery date');
		return blank ? required(field) : shown(editor.issuesAt(field)).find((x) => x.blocking);
	};
	const companyError = $derived(firstBlocking('company'));
	const companyNotes = $derived(shown(editor.issuesAt('company')).filter((x) => !x.blocking && x.code !== 'company_prospect' && x.code !== 'company_exists'));
	const nameError = $derived(firstBlocking('name'));
	const deliveryError = $derived(firstBlocking('delivery_date'));
	const deliveryNotes = $derived(shown(editor.issuesAt('delivery_date')).filter((x) => !x.blocking));
	const templateIssues = $derived(shown(editor.issuesAt('template_id')));
	const planIssues = $derived(shown(editor.issues.filter((x) => x.field === 'milestones' || x.field.startsWith('assignments'))));
	const otherIssues = $derived(shown(editor.issues.filter((x) => x.field === 'brief_note' || x.field === 'code' || x.field === 'client_people')).filter((x) => x.blocking));
	// The helper's draft cannot make this project (used, expired, not theirs): it can still be created as their own.
	const helperIssues = $derived(shown(editor.issuesAt('helper_draft_id')).filter((x) => x.blocking));

	// ---- the template
	// Nothing is shown chosen before the server has said which plan this is.
	// The plan's milestones are not the template's any more: no template is the chosen one.
	const changedId = $derived(changedFrom(draft, preview));
	const changedName = $derived(changedId ? templates.find((t) => t.id === changedId)?.name : undefined);
	const chosenTemplate = $derived(changedId ? undefined : draft.template_id !== undefined ? draft.template_id : preview ? (preview.template?.id ?? null) : undefined);
	/** Another template, or the same one again: the plan starts again from it, so what was changed here goes. */
	async function pickTemplate(id: string | null, name: string) {
		if (id === chosenTemplate) return;
		if (
			planEdited(editor.draft, preview) &&
			!(await confirmAction({
				title: id === null ? 'Start the plan without a template?' : `Use ${name}?`,
				body: 'The plan starts again: the milestones you changed, the dates you set and the people you chose are cleared.',
				confirmLabel: id === null ? 'Start without one' : `Use ${name}`
			}))
		)
			return;
		editor.change(setTemplate(editor.draft, id));
	}
	const usualTemplate = $derived(preview?.assumed.includes('template') ? preview.template?.name : undefined);
	const creatorOnAll = $derived(preview?.assumed.includes('creator_on_milestones') ?? false);
	const workingDays = $derived(preview?.delivery_date && preview.delivery_date === draft.delivery_date ? preview.working_days : null);

	// ---- the brief
	let files = $state<File[]>([]);
	let picker = $state<HTMLInputElement>();
	let over = $state(false);
	function takeFiles(list: FileList | null | undefined) {
		if (list) files = [...files, ...list];
		if (picker) picker.value = '';
	}

	function createdText(d: DraftCreated | null): string {
		const warn = d?.warnings ?? [];
		return [
			'Project created. Nothing is sent yet.',
			warn.some((w) => w.code === 'delivery_too_soon') ? 'There are few working days until the delivery: check the dates.' : '',
			warn.some((w) => w.code === 'delivery_not_working_day') && draft.delivery_date ? `${rowDay(draft.delivery_date)} is not a working day.` : ''
		]
			.filter(Boolean)
			.join(' ');
	}

	async function focusFirstProblem() {
		await tick();
		document.querySelector<HTMLElement>('main [aria-invalid="true"]')?.focus();
	}

	async function create(event: SubmitEvent) {
		event.preventDefault();
		if (mutator.busy) return;
		tried = true;
		message = '';
		if (missing.length > 0) {
			await focusFirstProblem();
			return;
		}
		const { body, clientRows } = requestOf($state.snapshot(editor.draft));
		const result = await mutator.run<DraftCreated>(() => postJson(fetch, '/api/projects/draft', body), {
			invalidate: false,
			messages: {
				draft_invalid: 'Some parts need a change first. They are marked on the page.',
				not_found: 'You may not create this project or invite someone to it.',
				rate_limited: 'Too many invitations were sent just now. Wait a few minutes and try again.'
			},
			done: createdText,
			onOk: async (d) => {
				if (!d) return;
				// The draft has made its project: nothing more is saved to it.
				editor.detach();
				keepBrief(d.id, files);
				// Every list the new project is in reads again; this page's own draft is not asked for again.
				await goto(`/projects/${d.id}`, { invalidateAll: true });
			}
		});
		if (result.status === 'error' && result.code === 'draft_invalid' && result.res) {
			const refused = (await result.res
				.clone()
				.json()
				.catch(() => null)) as { issues?: DraftIssue[] } | null;
			editor.refuse(refused?.issues ?? [], clientRows);
			void editor.refresh();
			await focusFirstProblem();
		}
		message = messageOf(result);
	}
</script>

<form class="draft" onsubmit={create} oninput={() => (message = '')} novalidate>
	{#if editor.helper}
		<div class="helped" data-testid="helper-note">
			<p>The helper filled in the parts marked <span class="pill">Helper</span>. Check each one, then press Create: nothing is made before.</p>
			{#each helperNotes as n (n)}<p class="warn">{n}</p>{/each}
			{#if editor.kept}<p class="warn" role="status" data-testid="draft-kept">{editor.kept}</p>{/if}
		</div>
	{/if}
	<div class="basics">
		<Field
			label="Company"
			width="full"
			error={companyError ? issueText(companyError, today) : ''}
			hint={companyStatus || 'Pick a company from the list, or type a new name to add one.'}
		>
			{#snippet children(a)}
				<SuggestInput bind:value={companyText} options={companies.map(companyLabel)} maxlength={120} placeholder="Search or add a company" {...a.input} />
			{/snippet}
		</Field>
		<HelperMark {editor} field="company" />
		{#each companyNotes as x (`${x.code}-${x.company_id ?? ''}`)}
			<p class="warn" data-testid="company-note">{issueText(x, today)}</p>
		{/each}
		{@render offers(editor.suggestionsAt('company'))}

		<Field label="Project name" width="full" error={nameError ? issueText(nameError, today) : ''}>
			{#snippet children(a)}
				<input class="input" type="text" maxlength="120" autocomplete="off" value={draft.name ?? ''} oninput={(e) => editor.change({ ...editor.draft, name: e.currentTarget.value }, { typing: true })} {...a.input} />
			{/snippet}
		</Field>
		<HelperMark {editor} field="name" />

		<Field label="Delivery date" width="full" error={deliveryError ? issueText(deliveryError, today) : ''} hint={workingDays != null ? `${workingDays} working ${workingDays === 1 ? 'day' : 'days'} from today, today included` : 'The plan is worked back from it.'}>
			{#snippet children(a)}
				<DatePicker value={draft.delivery_date ?? ''} label="Delivery date" min={today} {holidays} onValueChange={(v) => editor.change({ ...editor.draft, delivery_date: v || null })} {...a.kit} />
			{/snippet}
		</Field>
		<HelperMark {editor} field="delivery_date" />
		<div class="notes" role="status">
			{#each deliveryNotes as x (x.code)}
				<p class="warn" data-testid="delivery-note" data-code={x.code}>{issueText(x, today)}</p>
			{/each}
		</div>
		{@render offers(editor.suggestionsAt('delivery_date'))}
	</div>

	<section class="part" aria-labelledby="plan-h">
		<div class="part-head">
			<h2 id="plan-h">Plan</h2>
			{#if editor.loading}<span class="quiet" aria-hidden="true">Working it out…</span>{/if}
		</div>
		<div class="chips" role="group" aria-label="Plan template">
			{#each templates as t (t.id)}
				<button type="button" class="btn quiet small choice" aria-pressed={chosenTemplate === t.id} onclick={() => void pickTemplate(t.id, t.name)}>{t.name}</button>
			{/each}
			<button type="button" class="btn quiet small choice" aria-pressed={chosenTemplate === null} onclick={() => void pickTemplate(null, '')}>No plan template</button>
			<HelperMark {editor} field="template_id" />
		</div>
		{#if changedId && changedName}
			<p class="quiet changed" data-testid="plan-changed">
				<span>Changed from {changedName}: this plan is the project’s own.</span>
				<button type="button" class="btn quiet small" onclick={() => void pickTemplate(changedId, changedName)}>Go back to {changedName}</button>
			</p>
		{/if}
		{#if usualTemplate}<p class="quiet" data-testid="usual-template">{usualTemplate} is the usual plan template.</p>{/if}
		{#each [...templateIssues, ...planIssues] as x (`${x.code}-${x.field}`)}
			<p class:warn={!x.blocking} class:bad={x.blocking}>{issueText(x, today)}</p>
		{/each}
		{@render offers(editor.suggestionsAt('template_id'))}
		{#if creatorOnAll}<p class="quiet" data-testid="creator-note">You are on every milestone, as you run this project.</p>{/if}
		<PlanRows {editor} {today} {tried} canEditPlan={can.editPlan} canAssign={can.assign} />
	</section>

	{#if can.invite}
		<section class="part" aria-labelledby="client-h">
			<div class="part-head"><h2 id="client-h">People at the client</h2></div>
			<p class="quiet">Each is invited as a client lead when you send the plan. Nothing reaches them before.</p>
			<ClientPeople {editor} {tried} />
		</section>
	{/if}

	<section class="part" aria-labelledby="settings-h">
		<div class="part-head"><h2 id="settings-h">Settings</h2></div>
		<SettingsPart {editor} canShare={can.share} />
	</section>

	<section class="part" aria-labelledby="brief-h">
		<div class="part-head"><h2 id="brief-h">Brief</h2></div>
		<div
			class="drop"
			class:over
			role="group"
			aria-label="Brief files"
			ondragover={(e) => {
				e.preventDefault();
				over = true;
			}}
			ondragleave={() => (over = false)}
			ondrop={(e) => {
				e.preventDefault();
				over = false;
				takeFiles(e.dataTransfer?.files);
			}}
		>
			<span class="drop-hint">Drop the brief files here, or</span>
			<button type="button" class="btn quiet small" disabled={!ready} onclick={() => picker?.click()}>Add brief files</button>
			<input bind:this={picker} type="file" multiple hidden accept={acceptFor('brief')} data-testid="brief-files" onchange={(e) => takeFiles(e.currentTarget.files)} />
		</div>
		{#if files.length > 0}
			<ul class="files" aria-label="Brief files">
				{#each files as f, i (`${f.name}-${i}`)}
					<li>
						<span>{f.name}, {formatBytes(f.size)}</span>
						<button type="button" class="btn quiet small" aria-label="Remove {f.name}" onclick={() => (files = files.filter((_, j) => j !== i))}>Remove</button>
					</li>
				{/each}
			</ul>
			<p class="quiet">Everyone on the project, the client included, sees these under their own file names.</p>
		{/if}
		<Field label="Note about the brief" optional width="full" hint="For the studio only." error={editor.issuesAt('brief_note').map((x) => issueText(x, today))[0] ?? ''}>
			{#snippet children(a)}
				<textarea class="input" rows="2" maxlength="2000" value={draft.brief_note ?? ''} oninput={(e) => editor.change({ ...editor.draft, brief_note: e.currentTarget.value }, { typing: true })} {...a.input}></textarea>
			{/snippet}
		</Field>
		<HelperMark {editor} field="brief_note" />
	</section>

	{#each otherIssues as x (`${x.code}-${x.field}`)}
		<p class="bad">{issueText(x, today)}</p>
	{/each}
	{#each helperIssues as x (x.code)}
		<p class="bad" data-testid="helper-draft-issue">
			{issueText(x, today)}
			<button
				type="button"
				class="btn quiet small"
				onclick={() => {
					const own = { ...editor.draft };
					delete own.helper_draft_id;
					editor.detach();
					editor.change(own);
				}}>Make it my own</button
			>
		</p>
	{/each}
	{#if editor.stale}<p class="quiet" role="status">The plan could not be updated just now. Check your connection.</p>{/if}
	<FormMessage {message} />
	<p class="actions">
		<button class="btn" type="submit" disabled={!ready} aria-disabled={mutator.busy ? 'true' : undefined}>{mutator.busy ? 'Creating' : 'Create project'}</button>
		<span class="note" data-testid="create-note">
			{#if missing.length > 0}Still needed: {missing.join(', ')}.{:else}The client is told nothing until you send the plan.{/if}
		</span>
	</p>
</form>

{#snippet offers(list: DraftSuggestion[])}
	{#if list.length > 0}
		<p class="offers">
			{#each list as s, k (`${s.code}-${k}`)}
				<button type="button" class="btn quiet small" onclick={() => take(s)}>{suggestionLabel(s, today)}</button>
			{/each}
		</p>
	{/if}
{/snippet}

<style>
	.draft {
		display: grid;
		gap: var(--space-7);
		/* On a phone the bottom bar never covers Create. */
		padding-bottom: var(--bottom-bar-space, 0px);
	}
	.basics {
		display: grid;
		gap: var(--space-3);
		max-width: 32rem;
	}
	.basics :global(.fld + .fld) {
		margin: 0;
	}
	.part {
		display: grid;
		gap: var(--space-3);
		min-width: 0;
	}
	.part-head {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-3);
	}
	h2 {
		margin: 0;
		font: var(--t-head);
		color: var(--text-strong);
	}
	.helped {
		display: grid;
		gap: var(--space-1);
		max-width: 40rem;
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
	}
	.helped p {
		margin: 0;
	}
	.pill {
		padding: 0 var(--space-2);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-round);
		color: var(--text-strong);
	}
	.notes {
		display: grid;
		gap: var(--space-1);
	}
	.notes:empty {
		display: none;
	}
	.chips,
	.offers {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin: 0;
	}
	.quiet,
	.warn,
	.bad,
	.note {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.warn {
		color: var(--warning);
	}
	.changed {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
	.bad {
		color: var(--danger);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
		margin: 0;
	}
	.drop {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		max-width: 32rem;
		padding: var(--space-3) var(--space-4);
		border: 1px dashed var(--control-line);
		border-radius: var(--radius-input);
		color: var(--text-strong);
	}
	.over {
		background: var(--surface-2);
	}
	.files {
		list-style: none;
		margin: 0;
		padding: 0;
		max-width: 32rem;
	}
	.files li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		border-bottom: 1px solid var(--border);
	}
	.part :global(.fld.full) {
		max-width: 32rem;
	}
	/* "Drop here" means nothing on a phone. */
	@media (max-width: 767px) {
		.drop-hint {
			display: none;
		}
		.drop {
			justify-content: flex-start;
		}
	}
</style>
