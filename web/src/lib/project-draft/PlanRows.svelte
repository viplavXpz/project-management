<!--
	The draft's plan, dated: one row per milestone with its kind, its dates (worked back from the
	delivery, or set here) and its people, each problem and suggestion right under its row. On a
	phone each row is a small card.
-->
<script lang="ts">
	import HelperMark from './HelperMark.svelte';
	import { KIND_LABEL, rowDay } from '$lib/format';
	import Combobox from '$lib/ui/Combobox.svelte';
	import DateRangePicker from '$lib/ui/DateRangePicker.svelte';
	import type { Option } from '$lib/ui/types';
	import { accept, candidateHint, issueText, peopleOn, planMatches, rowDates, rowPinned, setPeople, setRowDates, suggestionLabel, suggestionNote, unpinRow } from './draft';
	import type { DraftEditor } from './editor.svelte';

	let { editor, today, canEditPlan, canAssign }: { editor: DraftEditor; today: string; canEditPlan: boolean; canAssign: boolean } = $props();

	const preview = $derived(editor.preview);
	const plan = $derived(preview?.plan ?? []);
	const people = $derived(preview?.people ?? []);
	/** Rows are edited by their place: not while the plan shown is another template's. */
	const editable = $derived(planMatches(editor.draft, preview));

	const kindOf = (k: string) => KIND_LABEL[k as keyof typeof KIND_LABEL] ?? k;
	const optionsFor = (row: number, start: string | null | undefined): Option[] =>
		people.map((c) => ({ value: c.user_id, label: c.name, hint: candidateHint(c, row, start, today) || undefined }));
	const named = (row: number) => peopleOn(editor.draft, row);
	/** On each review step (0125): each review and delivery row says its rounds. */
	const stepRounds = $derived(
		(editor.draft.round_mode ?? preview?.settings.round_mode) === 'milestone' ? (editor.draft.round_limit ?? preview?.settings.round_limit ?? 3) : null
	);
</script>

{#if plan.length === 0}
	<p class="quiet" data-testid="plan-empty">No milestones yet. Pick a plan template, or choose the delivery date for the final delivery.</p>
{:else}
	<div class="head" aria-hidden="true"><span>Milestone</span><span>Dates</span><span>People</span></div>
	<!-- svelte-ignore a11y_no_redundant_roles -->
	<ol role="list" aria-label="Milestones" data-testid="draft-plan">
		{#each plan as r, i (`${i}-${r.name}`)}
			<!-- "Nobody on it" waits for the dates: before them, every row would say it. -->
			{@const issues = editor.issuesAt(`milestones[${i}]`).filter((x) => issueText(x, today) && (x.code !== 'nobody_on_milestone' || !!r.start))}
			{@const offers = editor.suggestionsAt(`milestones[${i}]`)}
			{@const pinned = rowPinned(editor.draft, i)}
			{@const others = r.people.filter((p) => !named(i).includes(p.user_id))}
			<li data-testid="draft-row" data-row={i}>
				<!-- svelte-ignore a11y_role_supports_aria_props -->
				<!-- A focusable stop so a refused Create can land on this row (DraftForm focuses the first aria-invalid). -->
				<div class="name" role="group" aria-label={r.name} tabindex="-1" aria-invalid={issues.some((x) => x.blocking) ? 'true' : undefined}>
					<strong>{r.name}</strong><HelperMark {editor} field="milestones[{i}].people" />
					<span class="quiet">{kindOf(r.kind)}{#if r.added} · added: every plan ends with it{/if}{#if stepRounds !== null && r.kind !== 'internal'}<span data-testid="row-rounds"> · {stepRounds} {stepRounds === 1 ? 'review round' : 'review rounds'}</span>{/if}</span>
				</div>
				<div class="dates">
					{#if !r.start || !r.end}
						<span class="quiet">Follows the delivery date</span>
					{:else if r.kind === 'delivery' || !canEditPlan}
						<span class="num" data-testid="row-dates">{rowDates(r, today)}</span>
					{:else}
						<DateRangePicker
							disabled={!editable}
							label="Dates of {r.name}"
							value={{ start: r.start, end: r.end }}
							text={rowDates(r, today)}
							onValueChange={(v) => {
								if (v.start && v.end && preview) editor.change(setRowDates(editor.draft, preview, i, v));
							}}
						/>
						{#if pinned}
							<button type="button" class="btn text small" aria-label="Work out the dates of {r.name} again" onclick={() => editor.change(unpinRow(editor.draft, i))}>Work out again</button>
						{/if}
					{/if}
				</div>
				<div class="who">
					{#if canAssign && people.length > 0}
						<Combobox
							disabled={!editable}
							multiple
							label="People on {r.name}"
							placeholder={named(i).length > 0 ? 'Add someone' : 'Choose people'}
							values={named(i)}
							options={optionsFor(i, r.start)}
							onValueChange={(v) => editor.change(setPeople(editor.draft, i, v as string[]))}
						/>
						{#if others.length > 0}<span class="quiet" data-testid="row-also">Also on it: {others.map((p) => p.name).join(', ')}</span>{/if}
					{:else}
						<span>{r.people.map((p) => p.name).join(', ') || '—'}</span>
					{/if}
				</div>
				{#if issues.length > 0 || offers.length > 0}
					<div class="notes">
						{#each issues as x, k (`${x.code}-${x.field}-${k}`)}
							<p class:bad={x.blocking} data-testid="row-issue" data-code={x.code}>{issueText(x, today)}</p>
						{/each}
						{#if offers.length > 0}
							<p class="offers">
								{#each offers as s, k (`${s.code}-${s.user_id ?? k}`)}
									<button type="button" class="btn quiet small" disabled={!editable} onclick={() => editor.change(accept(editor.draft, s))}>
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
	{#if preview?.delivery_date}
		<p class="quiet foot" data-testid="plan-foot">
			Dates are worked back from the delivery, {rowDay(preview.delivery_date, today)}, over the studio's working days.{#if canEditPlan}{' '}Change a milestone's dates here; the final delivery's is the delivery date.{/if}
		</p>
	{/if}
{/if}

<style>
	.head,
	li {
		display: grid;
		grid-template-columns: minmax(8rem, 1fr) minmax(0, 19rem) minmax(0, 16rem);
		gap: var(--space-2) var(--space-4);
		align-items: start;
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
	@media (max-width: 1023px) {
		.head {
			display: none;
		}
		li {
			grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
			padding: var(--space-4) 0;
		}
		.name {
			grid-column: 1 / -1;
		}
	}
	@media (max-width: 767px) {
		li {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
