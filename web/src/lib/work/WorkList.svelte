<script lang="ts">
	import { formatRange } from '$lib/schedule/dates';
	/**
	 * My work. First "From the client": the comments the person has to fix, grouped by milestone
	 * with one Upload per group (not per card), each with the same status strip as a task. Then
	 * the work by date: Overdue, Today, This week, Later. The page does not reload after a change,
	 * so finished work stays in place until the person leaves (a slip is undone from the toast or
	 * by choosing another status). "Hide finished" hides the folded ones (remembered per browser).
	 */
	import { onMount } from 'svelte';
	import { invalidate } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import AddFiles from '$lib/upload/AddFiles.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import {
		draftLine,
		fixState,
		fixesHeading,
		GROUP_KEYS,
		GROUP_LABEL,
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

	let { view, me }: { view: WorkView; /** The signed-in person: where Undo sends passed work back. */ me: string } = $props();

	const mutator = useMutator();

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

	const groups = $derived.by(() => {
		const out: { key: GroupKey; items: WorkItemData[] }[] = [];
		for (const key of GROUP_KEYS) {
			const fromServer = view.groups.find((g) => g.group === key)?.items ?? [];
			const have = new Set(fromServer.map((i) => i.id));
			const extra = Object.values(kept)
				.filter((k) => k.group === key && !have.has(k.item.id))
				.map((k) => k.item);
			const all = [...fromServer, ...extra].sort(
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
	<div class="empty" data-testid="my-work-empty-wrap">
		{#if hideFinished}
			<EmptyState line="Nothing left to do: finished work is hidden." />
		{:else}
			<p class="empty-title" data-testid="my-work-empty">Nothing assigned to you right now.</p>
			<p class="muted">A milestone, a task or a client comment from a lead shows up here.</p>
		{/if}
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
				<div class="fix-group" data-fix-group={g.key}>
					<div class="group-head">
						<div class="gtext">
							<h3>{g.projectName}, {g.milestone}</h3>
							<p class="muted">
								{toDo(g) ? nextVersionLabel(g.due, g.placeholder) + '.' : 'All in the draft'}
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
							busy={busyId === f.comment_id || mutator.busy}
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
	<section class="block" aria-labelledby="g-checks" data-testid="work-checks">
		<h2 id="g-checks">To check <span class="count num">{checks.length}</span></h2>
		{#each checks as c, ci (c.request_id)}
			<div class="check" data-testid="work-check">
				<div class="gtext">
					<h3>{c.milestone_name}, Draft {c.draft}</h3>
					<p>{c.project.name}. Asked by {c.asked_by}.</p>
					{#if c.look_at}<p>Look at: {c.look_at}</p>{/if}
				</div>
				<a class="btn" class:quiet={ci > 0 || mainGroup >= 0} href={c.link} data-testid="check-open">
					Check<span class="sr-only"> {c.milestone_name}, Draft {c.draft}</span>
				</a>
			</div>
		{/each}
	</section>
{/if}

{#if drafts.length}
	<section class="block" aria-labelledby="g-drafts" data-testid="work-drafts">
		<h2 id="g-drafts">Your drafts <span class="count num">{drafts.length}</span></h2>
		{#each drafts as d, di (d.version_id)}
			<div class="check" data-testid="work-draft">
				<div class="gtext">
					<h3>{d.milestone.name}, Draft {d.draft}</h3>
					<p>{d.project.name}</p>
					<p class:warn={d.state === 'needs_work'} class:ok={d.state === 'passed'}>{draftLine(d)}</p>
				</div>
				<a class="btn" class:quiet={di > 0 || checks.length > 0 || mainGroup >= 0} href={d.link} data-testid="draft-open">
					Open<span class="sr-only"> {d.milestone.name}, Draft {d.draft}</span>
				</a>
			</div>
		{/each}
	</section>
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
		<section class="block" aria-labelledby={`g-${g.key}`} data-work-group={g.key}>
			<h2 id={`g-${g.key}`}>
				{GROUP_LABEL[g.key]}
				<span class="count num" data-testid={`count-${g.key}`}>{g.items.length}</span>
			</h2>
			{#each g.items as item (item.id)}
				<WorkRow
					{item}
					today={view.today}
					status={statusOf(item)}
					moved={item.moved_from ? `Moved from ${formatRange(item.moved_from.start, item.moved_from.end)}` : null}
					error={errors[item.id] ?? ''}
					busy={busyId === item.id || mutator.busy}
					onstatus={(s) => change(g.key, item, s)}
				/>
			{/each}
		</section>
	{/if}
{/each}

{#if total > 0}
	<label class="hide">
		<input type="checkbox" checked={hideFinished} onchange={(e) => setHide(e.currentTarget.checked)} />
		Hide finished
	</label>
{/if}

<style>
	.block {
		margin-top: var(--space-7);
	}
	.block:first-of-type {
		margin-top: 0;
	}
	h2 {
		margin: 0 0 var(--space-3);
		font: var(--t-head);
		color: var(--text-strong);
	}
	.count {
		margin-left: var(--space-2);
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.fix-group {
		margin-top: var(--space-5);
		border-top: 1px solid var(--border);
	}
	.group-head {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-3);
		padding: var(--space-4) 0 var(--space-2);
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
	.check {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		padding: var(--space-3) 0;
		border-top: 1px solid var(--border);
	}
	.gtext .warn {
		color: var(--warning);
	}
	.gtext .ok {
		color: var(--text-strong);
	}
	.pass-all {
		margin-top: var(--space-2);
	}
	.hide {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		margin-top: var(--space-6);
		font: var(--t-label);
		color: var(--text-2);
	}
	.empty {
		margin-bottom: var(--space-5);
	}
	.empty p {
		margin: 0;
	}
	.empty-title {
		font: var(--t-head);
		color: var(--text-strong);
		margin-bottom: var(--space-2) !important;
	}
</style>
