<script lang="ts">
	import { formatRange } from '$lib/schedule/dates';
	/**
	 * My work. First "From the client": the comments the person has to fix, grouped by milestone
	 * with one Upload per group (not per card), each with the same status strip as a task. Then
	 * the work by what to do: Late, Today (its start has come), Coming up. The page does not reload after a change,
	 * so finished work stays in place until the person leaves (a slip is undone from the toast or
	 * by choosing another status). "Hide finished" hides the folded ones (remembered per browser).
	 */
	import { onMount } from 'svelte';
	import { invalidate } from '$app/navigation';
	import { page } from '$app/state';
	import { sendJson } from '$lib/api/client';
	import AddFiles from '$lib/upload/AddFiles.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import {
		draftLine,
		fixState,
		fixesHeading,
		GROUP_KEYS,
		GROUP_LABEL,
		groupOf,
		nextVersionLabel,
		versionOfLink,
		type FixState,
		type GroupKey,
		type WorkStatusValue
	} from './labels';
	import type { WorkFixData, WorkItemData, WorkView } from './types';
	import FixRow from './FixRow.svelte';
	import PassOnDialog from './PassOnDialog.svelte';
	import WorkRow from './WorkRow.svelte';

	let {
		view,
		me,
		accessEndsOn = null
	}: {
		view: WorkView;
		/** The signed-in person: where Undo sends passed work back. */
		me: string;
		/** A freelancer's last day: a job ending after it is flagged. */
		accessEndsOn?: string | null;
	} = $props();

	const mutator = useMutator();
	/** UX 10.10: "Preview as" is read-only: the controls look it, before they are pressed. */
	const previewing = $derived(!!page.data.me?.preview_of);

	// What the person set here, by item id; and the items they finished, kept after a refetch.
	let set = $state<Record<string, WorkStatusValue>>({});
	let kept = $state<Record<string, { group: GroupKey; item: WorkItemData }>>({});
	let errors = $state<Record<string, string>>({});
	let busyId = $state<string | null>(null);
	// Fixes: the Done mark and the started state, as last saved here.
	let fixSet = $state<Record<string, { done: boolean; status: string }>>({});
	let fixErrors = $state<Record<string, string>>({});

	const HIDE_KEY = 'xp.work.hideFinished';
	let hideFinished = $state(false);
	onMount(() => {
		try {
			hideFinished = localStorage.getItem(HIDE_KEY) === '1';
		} catch {
			// Storage blocked: the default stands.
		}
	});
	function setHide(v: boolean) {
		hideFinished = v;
		try {
			localStorage.setItem(HIDE_KEY, v ? '1' : '0');
		} catch {
			// The choice lasts for this page only.
		}
	}

	function statusOf(item: WorkItemData): WorkStatusValue {
		return set[item.id] ?? (item.status as WorkStatusValue);
	}
	function stateOfFix(f: WorkFixData): FixState {
		return fixState(fixSet[f.comment_id] ?? f);
	}

	// Every item the server sent, regrouped by what the person must do (see `groupOf`).
	const everyItem = $derived.by(() => {
		const buckets: Record<GroupKey, WorkItemData[]> = { late: [], today: [], coming: [] };
		const have = new Set<string>();
		for (const g of view.groups) {
			for (const item of g.items) {
				have.add(item.id);
				buckets[groupOf(g.group, item, view.today)].push(item);
			}
		}
		for (const k of Object.values(kept)) if (!have.has(k.item.id)) buckets[k.group].push(k.item);
		return buckets;
	});
	const groups = $derived.by(() => {
		const out: { key: GroupKey; items: WorkItemData[] }[] = [];
		for (const key of GROUP_KEYS) {
			const all = [...everyItem[key]].sort(
				(a, b) =>
					a.end.localeCompare(b.end) ||
					a.start.localeCompare(b.start) ||
					a.project.code.localeCompare(b.project.code)
			);
			out.push({ key, items: hideFinished ? all.filter((i) => statusOf(i) !== 'done') : all });
		}
		return out;
	});
	// The client's comments, in groups by milestone (one Upload each), the nearest date first.
	interface FixGroup {
		key: string;
		projectId: string;
		projectName: string;
		milestone: string;
		due: string;
		placeholder: boolean;
		onHold: boolean;
		fromVersionId: string | null;
		fixes: WorkFixData[];
	}
	const fixGroups = $derived.by(() => {
		const map = new Map<string, FixGroup>();
		for (const g of view.groups) {
			for (const f of g.fixes) {
				const key = `${f.project.id}|${f.milestone_name}`;
				let grp = map.get(key);
				if (!grp) {
					grp = {
						key,
						projectId: f.project.id,
						projectName: f.project.name,
						milestone: f.milestone_name,
						due: f.due,
						placeholder: f.is_placeholder,
						onHold: !!f.on_hold,
						fromVersionId: versionOfLink(f.link),
						fixes: []
					};
					map.set(key, grp);
				}
				if (f.due < grp.due) grp.due = f.due;
				grp.fixes.push(f);
			}
		}
		return [...map.values()]
			.map((g) => ({ ...g, fixes: g.fixes.sort((a, b) => (a.number ?? 0) - (b.number ?? 0)) }))
			.sort((a, b) => a.due.localeCompare(b.due) || a.projectName.localeCompare(b.projectName));
	});
	// Pass on: the comments being passed (one or all of a group), and the dialog's state.
	let passing = $state<{ projectId: string; ids: string[]; about: string } | null>(null);
	let passOpen = $state(false);
	function pass(g: FixGroup, fixes: WorkFixData[]) {
		const one = fixes.length === 1 ? fixes[0] : null;
		passing = {
			projectId: g.projectId,
			ids: fixes.map((f) => f.comment_id),
			about: one ? (one.no_text ? 'A comment with no text' : one.body) : `${fixes.length} comments on ${g.projectName}, ${g.milestone}`
		};
		passOpen = true;
	}
	const toFix = (g: FixGroup) => g.fixes.filter((f) => !f.in_draft && stateOfFix(f) !== 'done');
	const passable = (g: FixGroup) => toFix(g).filter((f) => f.can_pass_on);
	// "They came straight to you": only when the portal gave every one of them to the one who made the film.
	const straight = (g: FixGroup) => toFix(g).length > 0 && toFix(g).every((f) => f.auto);
	const fixTotal = $derived(fixGroups.reduce((n, g) => n + g.fixes.length, 0));
	// A fix in a draft is out of the person's hands: it is listed, but it is not work to fix.
	const openFixes = $derived(
		fixGroups.reduce((n, g) => n + g.fixes.filter((f) => !f.in_draft && stateOfFix(f) !== 'done').length, 0)
	);
	const finishedFix = (f: WorkFixData) => !!f.in_draft || stateOfFix(f) === 'done';
	// "Hide finished" is offered only when something is finished.
	const hasFinished = $derived(
		GROUP_KEYS.some((k) => everyItem[k].some((i) => statusOf(i) === 'done')) ||
			fixGroups.some((g) => g.fixes.some((f) => finishedFix(f)))
	);
	const toDo = (g: FixGroup) => g.fixes.some((f) => !f.in_draft);
	const mainGroup = $derived(fixGroups.findIndex(toDo));
	// Drafts a colleague waits for the person to check (QC), oldest first.
	const checks = $derived(view.checks ?? []);
	// Drafts that came back from QC: to change, or to share.
	const drafts = $derived(view.drafts ?? []);
	const total = $derived(groups.reduce((n, g) => n + g.items.length, 0) + fixTotal + checks.length + drafts.length);

	async function change(key: GroupKey, item: WorkItemData, status: WorkStatusValue): Promise<boolean> {
		errors[item.id] = '';
		busyId = item.id;
		const path = `/api/me/work/${item.kind === 'task' ? 'tasks' : 'milestones'}/${item.id}/status`;
		const result = await mutator.run(() => sendJson(fetch, 'PUT', path, { status }), {
			invalidate: false,
			done: status === 'done' ? `${item.name} marked done` : 'Status updated'
		});
		busyId = null;
		if (result.status === 'ok') {
			set[item.id] = status;
			if (status === 'done') kept[item.id] = { group: key, item: { ...item, status } };
			else delete kept[item.id];
			return true;
		}
		errors[item.id] = messageOf(result);
		return false;
	}

	const api = (f: WorkFixData) => `/api/projects/${encodeURIComponent(f.project.id)}/comments/${encodeURIComponent(f.comment_id)}`;

	/** Moves a fix to a state; two calls where the Done mark and the start differ. */
	async function moveFix(f: WorkFixData, to: FixState): Promise<boolean> {
		const id = f.comment_id;
		const now0 = fixSet[id] ?? { done: f.done, status: f.status };
		fixErrors[id] = '';
		busyId = id;
		const steps = async (): Promise<Response> => {
			let state = { ...now0 };
			if (state.done && to !== 'done') {
				const r = await sendJson(fetch, 'PUT', `${api(f)}/done`, { done: false });
				if (!r.ok) return r;
				state = { ...state, done: false };
			}
			if (to === 'done') return sendJson(fetch, 'PUT', `${api(f)}/done`, { done: true });
			if (to === 'in_progress' && state.status !== 'in_progress') {
				return sendJson(fetch, 'POST', `${api(f)}/status`, { action: 'start' });
			}
			if (to === 'not_started' && state.status === 'in_progress') {
				return sendJson(fetch, 'POST', `${api(f)}/status`, { action: 'reopen' });
			}
			return new Response(null, { status: 204 });
		};
		const result = await mutator.run(steps, {
			invalidate: false,
			done: to === 'done' ? 'Marked done, waiting for the next version' : 'Status updated',
			undo:
				to === 'done'
					? async () => {
							const r = await sendJson(fetch, 'PUT', `${api(f)}/done`, { done: false });
							if (r.ok) fixSet[id] = { done: false, status: now0.status };
							return r;
						}
					: undefined
		});
		busyId = null;
		if (result.status === 'ok') {
			fixSet[id] = {
				done: to === 'done',
				status: to === 'in_progress' ? 'in_progress' : to === 'not_started' ? 'open' : now0.status
			};
			return true;
		}
		fixErrors[id] = messageOf(result);
		return false;
	}

	function fixOptions(g: FixGroup) {
		return g.fixes.filter((f) => !f.in_draft).map((f) => ({
			id: f.comment_id,
			number: f.number,
			body: f.no_text ? '' : f.body,
			done: stateOfFix(f) === 'done'
		}));
	}
</script>

{#if total === 0}
	<div data-testid="my-work-empty-wrap">
		<!-- `count={0}` is what draws the empty line (List shows `empty` at 0); the heading row, its
		     count included, is hidden with `hideLabel`, so no "0" shows (review 5.8). -->
		<List label="My work" hideLabel count={0}>
			{#snippet empty()}
				{#if hideFinished}
					<EmptyState line="Nothing left to do: finished work is hidden." />
				{:else}
					<EmptyState
						testid="my-work-empty"
						line={accessEndsOn
							? 'Nothing assigned to you right now. The milestones, tasks and client comments your Lead Artist gives you show up here.'
							: 'Nothing assigned to you right now. Milestones, tasks, client comments and drafts to check that are given to you show up here.'}
					/>
				{/if}
			{/snippet}
		</List>
	</div>
{/if}
{#if hasFinished || hideFinished}
	<div class="tools">
		<label class="check hide">
			<input type="checkbox" checked={hideFinished} onchange={(e) => setHide(e.currentTarget.checked)} />
			Hide finished
		</label>
	</div>
{/if}
{#if view.truncated}
	<p class="muted" role="status">Showing the first 500 items. Finish some to see the rest.</p>
{/if}

{#if fixTotal > 0}
	<section class="block" aria-labelledby="from-client" data-work-fixes>
		<h2 id="from-client">{fixesHeading(openFixes)}</h2>
		{#each fixGroups as g, gi (g.key)}
			{@const shown = g.fixes.filter((f) => !(hideFinished && finishedFix(f)))}
			{#if shown.length > 0}
				<div class="fix-group box" data-fix-group={g.key}>
					<div class="group-head">
						<div class="gtext">
							<h3>{g.projectName}, {g.milestone}</h3>
							<p class="muted">
								{toDo(g) ? nextVersionLabel(g.due, g.placeholder, g.onHold) + '.' : 'All in the draft'}
								{#if straight(g)}<span data-testid="fix-straight">They came straight to you, because you made this film.</span>{/if}
							</p>
							{#if passable(g).length > 1}
								<button type="button" class="btn quiet pass-all" data-testid="pass-all" onclick={() => pass(g, passable(g))}>
									Pass all on…
								</button>
							{/if}
						</div>
						<AddFiles
							project={g.projectId}
							fromVersionId={g.fromVersionId}
							milestoneName={g.milestone}
							fixes={fixOptions(g)}
							main={gi === mainGroup}
						/>
					</div>
					{#each shown as f (f.comment_id)}
						<FixRow
							fix={f}
							state={stateOfFix(f)}
							busy={busyId === f.comment_id || mutator.busy || previewing}
							error={fixErrors[f.comment_id] ?? ''}
							onstate={(to) => void moveFix(f, to)}
							onpass={() => pass(g, [f])}
						/>
					{/each}
				</div>
			{/if}
		{/each}
	</section>
{/if}

{#if checks.length}
	<div data-testid="work-checks">
		<List label="To check" count={checks.length}>
			{#each checks as c (c.request_id)}
				<ListRow
					name="{c.milestone_name}, Draft {c.draft}"
					href={c.link}
					detail="{c.project.name}. Asked by {c.asked_by}.{c.look_at ? ` Look at: ${c.look_at}` : ''}"
					action={{ label: 'Check', name: `Check ${c.milestone_name}, Draft ${c.draft}`, href: c.link, testid: 'check-open' }}
					testid="work-check"
				/>
			{/each}
		</List>
	</div>
{/if}

{#if drafts.length}
	<div data-testid="work-drafts">
		<List label={drafts.every((d) => d.made_by_me) ? 'Your drafts' : 'Drafts to share or change'} count={drafts.length}>
			{#each drafts as d (d.version_id)}
				<ListRow
					name="{d.milestone.name}, Draft {d.draft}"
					href={d.link}
					tone={d.state === 'needs_work' ? 'orange' : d.state === 'passed' ? 'green' : undefined}
					detail="{d.project.name}. {draftLine(d)}"
					action={{ label: 'Open', name: `Open ${d.milestone.name}, Draft ${d.draft}`, href: d.link, testid: 'draft-open' }}
					testid="work-draft"
				/>
			{/each}
		</List>
	</div>
{/if}

{#if passing}
	<PassOnDialog
		bind:open={passOpen}
		projectId={passing.projectId}
		commentIds={passing.ids}
		about={passing.about}
		undoTo={me}
		onchanged={() => void invalidate('app:work')}
	/>
{/if}

{#each groups as g (g.key)}
	{#if g.items.length}
		<div data-work-group={g.key}>
			<List label={GROUP_LABEL[g.key]} count={g.items.length}>
				{#each g.items as item (item.id)}
					<WorkRow
						{item}
						today={view.today}
						status={statusOf(item)}
						moved={item.moved_from ? `Moved from ${formatRange(item.moved_from.start, item.moved_from.end)}` : null}
						error={errors[item.id] ?? ''}
						busy={busyId === item.id || mutator.busy || previewing}
						{accessEndsOn}
						onstatus={(s) => change(g.key, item, s)}
					/>
				{/each}
			</List>
		</div>
	{/if}
{/each}

{#if total > 0}
	<p class="end muted" data-testid="work-end">That is everything assigned to you for now.</p>
{/if}

<style>
	.block {
		margin: 0 0 var(--space-6);
	}
	h2 {
		margin: 0 0 var(--space-3);
		font: var(--t-head);
		color: var(--text-strong);
	}
	.box {
		margin: 0 0 var(--space-4);
		background: var(--surface-1);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		overflow: clip;
	}
	.box > :global(article:last-child) {
		border-bottom: 0;
	}
	.group-head {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
		border-bottom: 1px solid var(--border);
	}
	.gtext {
		min-width: 0;
		flex: 1 1 14rem;
	}
	/* With the progress list under it the button must not jump to the left. */
	@media (min-width: 700px) {
		.group-head :global(.add-files) {
			margin-left: auto;
			justify-items: end;
		}
	}
	.gtext h3 {
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.gtext p {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
	}
	.pass-all {
		margin-top: var(--space-2);
	}
	.tools {
		display: flex;
		justify-content: flex-end;
		margin: 0 0 var(--space-2);
	}
	.hide {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		font: var(--t-label);
		color: var(--text-2);
	}
	.end {
		margin: var(--space-4) 0 0;
	}
</style>
