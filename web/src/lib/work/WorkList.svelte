<script lang="ts">
	/**
	 * My work (Plan 5 D15, D16): Overdue, Today, This week, Later, each with a count. An artist
	 * sets the status of their own items here. The page does not reload after a change, so
	 * finished work stays in place, greyed, until the person leaves (a slip of the finger can be
	 * undone by choosing another status). "Hide finished" hides the greyed ones (remembered per
	 * browser).
	 */
	import { sendJson } from '$lib/api/client';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { GROUP_KEYS, GROUP_LABEL, type GroupKey, type WorkStatusValue } from './labels';
	import type { WorkFixData, WorkItemData, WorkView } from './types';
	import FixItem from './FixItem.svelte';
	import WorkItem from './WorkItem.svelte';

	let { view }: { view: WorkView } = $props();

	const mutator = useMutator();

	// What the person set here, by item id; and the items they finished, kept after a refetch.
	let set = $state<Record<string, WorkStatusValue>>({});
	let kept = $state<Record<string, { group: GroupKey; item: WorkItemData }>>({});
	let errors = $state<Record<string, string>>({});
	let busyId = $state<string | null>(null);

	const HIDE_KEY = 'xp.work.hideFinished';
	let hideFinished = $state(false);
	$effect(() => {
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

	const groups = $derived.by(() => {
		const out: { key: GroupKey; items: WorkItemData[]; fixes: WorkFixData[] }[] = [];
		for (const key of GROUP_KEYS) {
			const fromServer = view.groups.find((g) => g.group === key)?.items ?? [];
			const fixes = view.groups.find((g) => g.group === key)?.fixes ?? [];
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
			out.push({ key, items: hideFinished ? all.filter((i) => statusOf(i) !== 'done') : all, fixes });
		}
		return out;
	});
	const total = $derived(groups.reduce((n, g) => n + g.items.length + g.fixes.length, 0));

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
</script>

<div class="tools">
	<label class="hide">
		<input type="checkbox" checked={hideFinished} onchange={(e) => setHide(e.currentTarget.checked)} />
		Hide finished
	</label>
	<p class="muted small">Dates are IST.</p>
</div>

{#if total === 0}
	<div class="empty">
		{#if hideFinished}
			<p class="empty-title" data-testid="my-work-empty">Nothing left to do: finished work is hidden.</p>
			<p class="muted">Untick "Hide finished" to see what you completed.</p>
		{:else}
			<p class="empty-title" data-testid="my-work-empty">Nothing assigned to you right now.</p>
			<p class="muted">
				When a lead gives you a milestone or a task, it shows up here with its dates and how many working days are left.
				This page refreshes when you come back to it.
			</p>
		{/if}
	</div>
{/if}
{#if view.truncated}
	<p class="muted" role="status">Showing the first 500 items. Finish some to see the rest.</p>
{/if}

{#each groups as g (g.key)}
	{#if g.items.length + g.fixes.length}
		<section class="group" aria-labelledby={`g-${g.key}`} data-work-group={g.key}>
			<h2 id={`g-${g.key}`}>
				{GROUP_LABEL[g.key]}
				<span class="count" data-testid={`count-${g.key}`}>{g.items.length + g.fixes.length}</span>
			</h2>
			<ul>
				{#each g.items as item (item.id)}
					<li>
						<WorkItem
							{item}
							today={view.today}
							status={statusOf(item)}
							error={errors[item.id] ?? ''}
							busy={busyId === item.id || mutator.busy}
							onstatus={(s) => change(g.key, item, s)}
						/>
					</li>
				{/each}
				{#each g.fixes as fix (fix.comment_id)}
					<li><FixItem {fix} today={view.today} /></li>
				{/each}
			</ul>
		</section>
	{/if}
{/each}

<style>
	.tools {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin-bottom: var(--space-3);
	}
	.hide {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 44px;
	}
	.small {
		font-size: 0.8rem;
		margin: 0;
	}
	.empty {
		margin-top: var(--space-4);
		padding: var(--space-5) var(--space-4);
		border: 1px dashed var(--border);
		border-radius: var(--radius-input);
		text-align: center;
	}
	.empty p {
		margin: 0 auto;
		max-width: 36rem;
	}
	.empty-title {
		font-size: 1.1rem;
		font-weight: 600;
		color: var(--text-strong);
		margin-bottom: var(--space-2) !important;
	}
	.group {
		margin-top: var(--space-4);
	}
	h2 {
		font-size: 1.1rem;
		margin: 0 0 var(--space-2);
	}
	.count {
		display: inline-block;
		min-width: 1.5rem;
		padding: 0 var(--space-2);
		border-radius: 999px;
		background: var(--border);
		font-size: 0.8rem;
		text-align: center;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-2);
		/* Wide screens: cards up to 40rem, two across when they fit, so the page is not a thin strip. */
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 26rem), 40rem));
	}
</style>
