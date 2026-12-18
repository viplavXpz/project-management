<!--
	The draft's plan: one row per milestone with its name, its kind, its dates (worked back from the
	delivery, or set here) and its people, each problem and suggestion right under its row. With the
	right to edit the plan, a milestone is renamed and its kind changed in place, added, removed and
	moved ("..."); the final delivery stays, and stays last. On a phone each row is a small card.

	The rows are the draft's own (`editor.rows`), drawn at once; their dates and people follow with
	each preview. Everything a row holds goes with it when it moves.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import HelperMark from './HelperMark.svelte';
	import { KIND_LABEL, rowDay } from '$lib/format';
	import MilestoneFields from '$lib/plan/MilestoneFields.svelte';
	import Combobox from '$lib/ui/Combobox.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { PLUS } from '$lib/ui/icons';
	import { moveEntries } from '$lib/ui/menu-order';
	import type { MenuEntry, Option } from '$lib/ui/types';
	import {
		MAX_ROWS,
		ROW_KINDS,
		accept,
		addRow,
		candidateHint,
		changeRow,
		issueText,
		moveRow,
		peopleOn,
		planMatches,
		removeRow,
		rowDates,
		rowPinned,
		setPeople,
		setRowDates,
		suggestionLabel,
		suggestionNote,
		unpinRow,
		type DraftMilestone
	} from './draft';
	import type { DraftEditor, ScreenRow } from './editor.svelte';

	let { editor, today, canEditPlan, canAssign, tried = false }: { editor: DraftEditor; today: string; canEditPlan: boolean; canAssign: boolean; tried?: boolean } = $props();

	const preview = $derived(editor.preview);
	const rows = $derived(editor.rows);
	const people = $derived(preview?.people ?? []);
	/** The draft's own rows are always the ones shown; a template's only once its preview is here. */
	const editable = $derived(!!editor.draft.milestones || planMatches(editor.draft, preview));

	let list = $state<HTMLElement>();
	let addButton = $state<HTMLButtonElement>();
	/** The name fields left once: an empty one is said from then on (or once Create was pressed). */
	let left = $state<Record<string, boolean>>({});
	/** What was just done to the plan, for a screen reader. */
	let said = $state('');

	const kindOf = (k: string) => KIND_LABEL[k as keyof typeof KIND_LABEL] ?? k;
	const kinds: Option[] = ROW_KINDS.map((k) => ({ value: k, label: kindOf(k) }));
	const nameOf = (r: ScreenRow) => r.name.trim() || `milestone ${r.i + 1}`;
	/** Where the preview has the row: its busy days are told by that place. */
	const seenAt = (r: ScreenRow) => (r.seen ? (preview?.plan.indexOf(r.seen) ?? -1) : -1);
	const optionsFor = (r: ScreenRow): Option[] =>
		people.map((c) => ({ value: c.user_id, label: c.name, hint: candidateHint(c, seenAt(r), r.seen?.start, today) || undefined }));
	const named = (row: number) => peopleOn(editor.draft, row);
	/** On each review step (0125): each review and delivery row says its rounds. */
	const stepRounds = $derived(
		(editor.draft.round_mode ?? preview?.settings.round_mode) === 'milestone' ? (editor.draft.round_limit ?? preview?.settings.round_limit ?? 3) : null
	);
	/** Milestones before the final delivery: those that can change places. */
	const movable = $derived(rows.filter((r) => r.kind !== 'delivery').length);

	const rename = (r: ScreenRow, name: string) => editor.changePlan(changeRow(editor.draft, preview, r.i, { name }), { typing: true });
	const setKind = (r: ScreenRow, kind: string) => editor.changePlan(changeRow(editor.draft, preview, r.i, { kind: kind as DraftMilestone['kind'] }));

	async function add(at?: number) {
		const edit = addRow(editor.draft, preview, at);
		editor.changePlan(edit);
		said = `Milestone added, ${edit.row + 1} of ${edit.order.length}. Type its name.`;
		// After the menu that asked for it has given its focus back.
		await tick();
		await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
		list?.querySelector<HTMLElement>(`[data-row="${edit.row}"] input`)?.focus();
	}
	function move(r: ScreenRow, by: -1 | 1) {
		editor.changePlan(moveRow(editor.draft, preview, r.i, by));
		said = `${nameOf(r)} moved ${by < 0 ? 'up' : 'down'}, now ${r.i + by + 1} of ${rows.length}.`;
	}
	async function remove(r: ScreenRow) {
		const who = named(r.i).length > 0;
		const dates = rowPinned(editor.draft, r.i);
		if (who || dates) {
			const ok = await confirmAction({
				title: `Remove ${nameOf(r)}?`,
				body: who && dates ? 'The dates you set and the people on it go with it.' : who ? 'The people on it go with it.' : 'The dates you set go with it.',
				confirmLabel: 'Remove milestone',
				danger: true
			});
			if (!ok) return;
		}
		// It may have moved while the question was open (the helper's change): by its key.
		const now = editor.rows.find((x) => x.key === r.key);
		if (!now) return;
		editor.changePlan(removeRow(editor.draft, preview, now.i));
		said = `${nameOf(r)} removed.`;
		await tick();
		await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
		addButton?.focus();
	}
	function actions(r: ScreenRow): MenuEntry[] {
		const full = rows.length >= MAX_ROWS;
		if (r.kind === 'delivery') return [{ label: 'Add a milestone before it', disabled: full, onselect: () => void add(r.i) }];
		return [
			...moveEntries(r.i, movable, (by) => move(r, by)),
			{ label: 'Add a milestone after it', disabled: full, onselect: () => void add(r.i + 1) },
			{ label: 'Remove', danger: true, onselect: () => void remove(r) }
		];
	}
</script>

{#if rows.length === 0}
	<p class="quiet" data-testid="plan-empty">No milestones yet. Pick a plan template, add your own, or choose the delivery date for the final delivery.</p>
{:else}
	<div class="plan" class:edit={canEditPlan}>
		<div class="head" aria-hidden="true"><span>Milestone</span><span>Dates</span><span>People</span></div>
		<!-- svelte-ignore a11y_no_redundant_roles -->
		<ol role="list" aria-label="Milestones" data-testid="draft-plan" bind:this={list}>
			{#each rows as r (r.key)}
				{@const i = r.i}
				{@const blank = !r.name.trim()}
				<!-- An empty name is said under its own field; "Nobody on it" waits for the dates: before them, every row would say it. -->
				{@const issues = editor
					.issuesAt(`milestones[${i}]`)
					.filter((x) => issueText(x, today) && !(blank && x.code === 'invalid_name') && (x.code !== 'nobody_on_milestone' || !!r.seen?.start))}
				{@const offers = editor.suggestionsAt(`milestones[${i}]`)}
				{@const pinned = rowPinned(editor.draft, i)}
				{@const others = (r.seen?.people ?? []).filter((p) => !named(i).includes(p.user_id))}
				{@const nameless = blank && (tried || left[r.key])}
				{@const bad = issues.some((x) => x.blocking) || nameless}
				{@const fixed = r.kind === 'delivery' || !canEditPlan}
				{@const dated = !!r.seen?.start && !!r.seen.end}
				<li data-testid="draft-row" data-row={i} data-name={r.name}>
					{#snippet rounds()}{stepRounds} {stepRounds === 1 ? 'review round' : 'review rounds'}{/snippet}
					{#snippet datesNote()}
						{#if !dated}
							<span class="quiet">{preview?.delivery_date ? 'Working it out' : 'Follows the delivery date'}</span>
						{:else}
							<span class="num" data-testid="row-dates">{rowDates(r.seen!, today)}</span>
						{/if}
					{/snippet}
					{#if canEditPlan}
						<MilestoneFields
							label={nameOf(r)}
							name={r.name}
							nameError={nameless ? 'Give this milestone a name.' : ''}
							nameErrorId="plan-name-{r.key}"
							invalid={bad}
							disabled={!editable}
							kind={r.kind}
							kinds={r.kind === 'delivery' ? null : kinds}
							dates={fixed || !dated ? null : { start: r.seen!.start!, end: r.seen!.end! }}
							datesText={dated ? rowDates(r.seen!, today) : undefined}
							{datesNote}
							people={canAssign && people.length > 0 ? named(i) : null}
							options={optionsFor(r)}
							onname={(text) => rename(r, text)}
							onnamedone={() => (left = { ...left, [r.key]: true })}
							onnamekey={(e) => {
								// Enter names the milestone; it does not create the project.
								if (e.key === 'Enter') e.preventDefault();
							}}
							onkind={(k) => setKind(r, k)}
							ondates={(v) => {
								if (preview) editor.change(setRowDates(editor.draft, preview, i, v));
							}}
							onpeople={(v) => editor.change(setPeople(editor.draft, i, v, preview))}
						>
							{#snippet kindNote()}
								<span class="quiet">{kindOf(r.kind)}: every plan ends with it{#if stepRounds !== null && r.kind !== 'internal'}<span data-testid="row-rounds"> · {@render rounds()}</span>{/if}</span>
							{/snippet}
							{#snippet underName()}
								{#if r.kind !== 'delivery' && stepRounds !== null && r.kind !== 'internal'}<span class="quiet" data-testid="row-rounds">{@render rounds()}</span>{/if}
								{@render marks(i)}
							{/snippet}
							{#snippet underDates()}
								{#if dated && !fixed && pinned}
									<button type="button" class="btn text small" aria-label="Work out the dates of {nameOf(r)} again" onclick={() => editor.change(unpinRow(editor.draft, i))}>Work out again</button>
								{/if}
							{/snippet}
							{#snippet peopleNote()}<span>{(r.seen?.people ?? []).map((p) => p.name).join(', ') || '—'}</span>{/snippet}
							{#snippet underPeople()}
								{#if canAssign && people.length > 0 && others.length > 0}<span class="quiet" data-testid="row-also">Also on it: {others.map((p) => p.name).join(', ')}</span>{/if}
							{/snippet}
						</MilestoneFields>
					{:else}
						<!-- svelte-ignore a11y_role_supports_aria_props -->
						<!-- A focusable stop so a refused Create can land on this row (DraftForm focuses the first aria-invalid). -->
						<div class="name" role="group" aria-label={r.name} tabindex="-1" aria-invalid={bad ? 'true' : undefined}>
							<strong>{r.name}</strong>{@render marks(i)}
							<span class="quiet">{kindOf(r.kind)}{#if r.added} · added: every plan ends with it{/if}{#if stepRounds !== null && r.kind !== 'internal'}<span data-testid="row-rounds"> · {@render rounds()}</span>{/if}</span>
						</div>
						<div class="dates">{@render datesNote()}</div>
						<div class="who">
							{#if canAssign && people.length > 0}
								<Combobox
									disabled={!editable}
									multiple
									label="People on {nameOf(r)}"
									placeholder={named(i).length > 0 ? 'Add someone' : 'Choose people'}
									values={named(i)}
									options={optionsFor(r)}
									onValueChange={(v) => editor.change(setPeople(editor.draft, i, v as string[], preview))}
								/>
								{#if others.length > 0}<span class="quiet" data-testid="row-also">Also on it: {others.map((p) => p.name).join(', ')}</span>{/if}
							{:else}
								<span>{(r.seen?.people ?? []).map((p) => p.name).join(', ') || '—'}</span>
							{/if}
						</div>
					{/if}
					{#if canEditPlan}
						<div class="more">{#if editable}<OverflowMenu label="More for {nameOf(r)}" items={actions(r)} />{/if}</div>
					{/if}
					{#if issues.length > 0 || offers.length > 0}
						<div class="notes">
							{#each issues as x, k (`${x.code}-${x.field}-${k}`)}
								<p class:bad={x.blocking} data-testid="row-issue" data-code={x.code}>{issueText(x, today)}</p>
							{/each}
							{#if offers.length > 0}
								<p class="offers">
									{#each offers as s, k (`${s.code}-${s.user_id ?? k}`)}
										<button type="button" class="btn quiet small" disabled={!editable} onclick={() => editor.change(accept(editor.draft, s, preview))}>
											<span>{suggestionLabel(s, today)}{#if suggestionNote(s)}<span class="note">{`, ${suggestionNote(s)}`}</span>{/if}</span>
										</button>
									{/each}
								</p>
							{/if}
						</div>
					{/if}
				</li>
			{/each}
		</ol>
	</div>
{/if}
{#if canEditPlan && editable}
	<div>
		<button type="button" class="btn quiet small" bind:this={addButton} disabled={rows.length >= MAX_ROWS} onclick={() => void add()}><Icon path={PLUS} size={18} />Add a milestone</button>
	</div>
{/if}
<p class="sr-only" role="status" data-testid="plan-said">{said}</p>
{#if rows.length > 0 && preview?.delivery_date}
	<p class="quiet foot" data-testid="plan-foot">
		Dates are worked back from the delivery, {rowDay(preview.delivery_date, today)}, over the studio's working days.{#if canEditPlan}{' '}Change a milestone's dates here; the final delivery's is the delivery date.{/if}
	</p>
{/if}

{#snippet marks(i: number)}
	{#if editor.filled(`milestones[${i}]`)}<HelperMark {editor} field="milestones[{i}]" />{:else}<HelperMark {editor} field="milestones[{i}].people" />{/if}
{/snippet}

<style>
	/* The rows fit the room they have, beside an open panel too. */
	.plan {
		container-type: inline-size;
	}
	.head,
	li {
		display: grid;
		grid-template-columns: minmax(8rem, 1fr) minmax(0, 19rem) minmax(0, 16rem);
		gap: var(--space-2) var(--space-4);
		align-items: start;
	}
	.edit .head,
	.edit li {
		grid-template-columns: minmax(10rem, 1fr) minmax(0, 18rem) minmax(0, 15rem) var(--hit-icon);
	}
	.head {
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
		font: var(--t-label);
		color: var(--text-2);
	}
	ol {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	.name {
		display: grid;
		min-width: 0;
		padding-top: var(--space-1);
	}
	.more {
		justify-self: end;
	}
	.name:focus-visible {
		outline: 2px solid var(--focus, currentColor);
		outline-offset: 2px;
	}
	.name strong {
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	.dates,
	.who {
		display: grid;
		justify-items: start;
		gap: var(--space-1);
		min-width: 0;
	}
	.dates :global(.ui-field),
	.who :global(.ui-combo) {
		width: 100%;
	}
	.dates > span,
	.who > span {
		padding-top: var(--space-1);
	}
	.quiet {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.notes {
		grid-column: 1 / -1;
		display: grid;
		gap: var(--space-1);
	}
	.notes p {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--warning);
	}
	.notes p.bad {
		color: var(--danger);
	}
	.notes .offers {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		color: var(--text);
	}
	.note {
		font-weight: 400;
		color: var(--text-2);
	}
	.foot {
		margin: var(--space-2) 0 0;
	}
	/* Narrower: the name on its own line, dates and people side by side under it. */
	@container (max-width: 47rem) {
		.head {
			display: none;
		}
		li,
		.edit li {
			grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
			padding: var(--space-4) 0;
		}
		li > :global(.name) {
			grid-column: 1 / -1;
		}
		.edit li {
			grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) var(--hit-icon);
		}
		.edit li > :global(.name) {
			grid-column: 1 / 3;
		}
		.more {
			grid-column: 3;
			grid-row: 1;
		}
		.edit li > :global(.dates) {
			grid-column: 1;
		}
		.edit li > :global(.who) {
			grid-column: 2 / 4;
		}
	}
	@container (max-width: 34rem) {
		li {
			grid-template-columns: minmax(0, 1fr);
		}
		.edit li {
			grid-template-columns: minmax(0, 1fr) var(--hit-icon);
		}
		.edit li > :global(.name) {
			grid-column: 1;
		}
		.more {
			grid-column: 2;
		}
		.edit li > :global(.dates),
		.edit li > :global(.who) {
			grid-column: 1 / -1;
		}
	}
</style>
