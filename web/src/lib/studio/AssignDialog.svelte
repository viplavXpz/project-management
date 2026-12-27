<!--
	"Assign 9 comments": the client's unassigned comments of one version, in full, and who makes them.
	One press gives all to the milestone's artist; each can go to someone else. Comments the client
	team disagrees on are left out of "Give all" and say so. From ten, tick boxes and a button per
	item. Assignments can be undone (nobody is told for 30 seconds).
-->
<script lang="ts">
	import { personHint } from '$lib/project/person-hint';
	import { untrack } from 'svelte';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import type { CommentStudio } from '$lib/review/types';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { createMutator, messageOf, NETWORK_ERROR } from '$lib/ui/mutate.svelte';
	import { versionName, type Thing } from './things';

	type S = components['schemas'];
	type Assignee = CommentStudio['assignee'];

	let { thing, onclose }: { thing: Thing | null; onclose: () => void } = $props();

	const MANY = 10;
	const mutator = createMutator();
	let comments = $state.raw<CommentStudio[] | null>(null);
	let people = $state.raw<{ user_id: string; name: string }[]>([]);
	let to = $state('');
	let picked = $state<string[]>([]);
	let message = $state('');
	const base = $derived(`/api/projects/${thing?.project_id}`);
	const me = $derived(page.data.me as S['MeResponse']);

	async function load(t: Thing) {
		comments = null;
		picked = [];
		message = '';
		to = '';
		try {
			const [c, p, o] = await Promise.all([
				api(fetch, `${base}/versions/${t.version_id}/comments`),
				api(fetch, `${base}/assignable`),
				api(fetch, `${base}/overview`)
			]);
			if (!c.ok) throw new Error();
			const wanted = new Set(t.comment_ids);
			const list = ((await c.json()) as S['CommentsStudio']).comments.filter((x) => wanted.has(x.id));
			// Without artist names the person can still take the work themselves.
			people = p.ok ? ((await p.json()) as S['Assignable'][]) : [{ user_id: me.user_id, name: 'me' }];
			const milestone = o.ok ? ((await o.json()) as S['ProjectOverview']).milestones.find((m) => m.id === t.milestone_id) : undefined;
			const working = milestone?.people?.map((x) => x.user_id) ?? [];
			to = people.find((x) => working.includes(x.user_id))?.user_id ?? (people.length === 1 ? people[0].user_id : '');
			comments = list;
		} catch {
			message = NETWORK_ERROR;
			comments = [];
		}
	}
	$effect(() => {
		const t = thing;
		if (t) untrack(() => void load(t));
	});

	const list = $derived(comments ?? []);
	const left = $derived(list.filter((c) => !c.assignee));
	const free = $derived(left.filter((c) => !c.disputed));
	const many = $derived(list.length >= MANY);
	const groups = $derived.by(() => {
		const by = new Map<string, CommentStudio[]>();
		for (const c of list) {
			const key = c.whole_version ? 'Whole version' : c.slot_name;
			by.set(key, [...(by.get(key) ?? []), c]);
		}
		return [...by.entries()];
	});
	const nameOf = (id: string) => people.find((p) => p.user_id === id)?.name ?? 'them';
	const count = (n: number) => `${n} ${n === 1 ? 'comment' : 'comments'}`;
	const personOptions = $derived(people.map((p) => ({ value: p.user_id, label: p.name, hint: personHint(p) || undefined })));
	const idOf = (a: Assignee): string => (a && 'user_id' in a ? ((a.user_id as string | null) ?? '') : '');
	const assigned = (person: string): Assignee => (person ? ({ user_id: person, name: nameOf(person) } as Assignee) : null);
	const giveAllLabel = $derived(
		`${free.length === left.length ? (left.length === 1 ? 'Give it' : `Give all ${left.length}`) : `Give ${free.length}`} to ${to ? nameOf(to) : '…'}`
	);

	async function give(ids: string[], person: string) {
		message = '';
		if (!person) {
			message = 'Choose a person.';
			return;
		}
		if (ids.length === 0) return;
		// Undo may come after the dialog has closed: the address is kept here.
		const at = base;
		const result = await mutator.run<{ assigned: string[]; disputed: string[] }>(
			() => sendJson(fetch, 'POST', `${at}/comments/assign`, { comment_ids: ids, user_id: person }),
			{
				done: (d) =>
					`${count(d?.assigned.length ?? ids.length)} given to ${nameOf(person)}${d?.disputed.length ? `. ${count(d.disputed.length)} left out: the client team disagrees` : ''}`,
				undo: async () => {
					let last = new Response(null, { status: 204 });
					for (const id of ids) {
						last = await sendJson(fetch, 'PUT', `${at}/comments/${id}/assignee`, { user_id: null });
						if (!last.ok) return last;
					}
					return last;
				},
				onOk: (d) => {
					const done = new Set(d?.assigned ?? ids);
					comments = list.map((c) => (done.has(c.id) ? { ...c, assignee: assigned(person) } : c));
					picked = picked.filter((id) => !done.has(id));
				}
			}
		);
		message = messageOf(result);
		if (result.status === 'ok' && left.length === 0) onclose();
	}

	/** One comment to one person, also a disputed one: that is a choice made for it by name. */
	async function giveOne(c: CommentStudio, person: string) {
		message = '';
		const before = idOf(c.assignee);
		const at = base;
		const put = (user_id: string) => sendJson(fetch, 'PUT', `${at}/comments/${c.id}/assignee`, { user_id: user_id || null });
		const result = await mutator.run(() => put(person), {
			done: person ? `Given to ${nameOf(person)}` : 'Given to nobody',
			undo: () => put(before),
			onOk: () => {
				comments = list.map((x) => (x.id === c.id ? { ...x, assignee: assigned(person) } : x));
			}
		});
		message = messageOf(result);
	}
</script>

<Dialog
	open={thing !== null}
	title="Assign {count(thing?.comment_ids?.length ?? 0)}"
	size="lg"
	class="assign"
	dismissible={!mutator.busy}
	onOpenChange={(o) => {
		if (!o) onclose();
	}}
>
	{#if thing}
		<p class="what">{thing.project_name}, {thing.milestone_name}, {versionName(thing)}</p>
		{#if comments === null}
			<p role="status">Loading the comments.</p>
		{:else}
			{#each groups as [name, rows] (name)}
				{@const open = rows.filter((c) => !c.assignee && !c.disputed)}
				{#if groups.length > 1}
					<div class="group">
						<h3>{name} <span class="num">{rows.length}</span></h3>
						{#if many && to && open.length > 0}
							<button type="button" class="btn quiet small" onclick={() => give(open.map((c) => c.id), to)}>Give {open.length} to {nameOf(to)}</button>
						{/if}
					</div>
				{/if}
				<ul>
					{#each rows as c (c.id)}
						<li data-testid="assign-row">
							{#if many}
								<label class="tick">
									<input
										type="checkbox"
										checked={picked.includes(c.id)}
										disabled={!!c.assignee}
										onchange={(e) => (picked = e.currentTarget.checked ? [...picked, c.id] : picked.filter((x) => x !== c.id))}
									/><span class="sr-only">Comment {c.number}</span>
								</label>
							{/if}
							<div class="words">
								<p><span class="num">{c.number}.</span> {c.no_text ? 'Not yet, no text' : c.body}</p>
								{#if c.disputed}
									<p class="warn">{c.disputed_by.length ? `${c.disputed_by.join(', ')} disagrees. Ask first` : 'The client team disagrees on this. Ask first'}</p>
								{/if}
							</div>
							<Select label="Who makes comment {c.number}" value={idOf(c.assignee)} options={[{ value: '', label: 'Nobody yet' }, ...personOptions]} onValueChange={(v) => giveOne(c, v)} />
						</li>
					{/each}
				</ul>
			{/each}
			<FormMessage {message} />
			<div class="foot">
				{#if people.length > 1}
					<label>
						<span>Give them to</span>
						<Select bind:value={to} label="Give them to" options={personOptions} placeholder="Choose a person" />
					</label>
				{/if}
				<div class="ui-dialog__actions">
					<button type="button" class="btn quiet" onclick={onclose}>Close</button>
					{#if many}
						<button
							type="button"
							class="btn"
							aria-disabled={mutator.busy || !to || picked.length === 0 ? 'true' : undefined}
							onclick={() => (picked.length === 0 ? (message = 'Tick the comments, or give all of one item above.') : void give(picked, to))}
							>Give {picked.length || ''} to {to ? nameOf(to) : '…'}</button
						>
					{:else if free.length > 0}
						<!-- Looks inactive until someone is chosen (UI audit 23 Dec, 65); pressed, it says what is missing. -->
						<button type="button" class="btn" data-testid="give-all" aria-disabled={mutator.busy || !to ? 'true' : undefined} onclick={() => give(free.map((c) => c.id), to)}
							>{giveAllLabel}</button
						>
					{/if}
				</div>
			</div>
		{/if}
	{/if}
</Dialog>

<style>
	.what {
		margin: calc(-1 * var(--space-2)) 0 var(--space-4);
		color: var(--text-2);
	}
	.group {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		min-height: var(--hit);
	}
	h3 {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	ul {
		list-style: none;
		margin: 0 0 var(--space-4);
		padding: 0;
		border-top: 1px solid var(--border);
	}
	li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 11rem;
		gap: var(--space-3);
		align-items: start;
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	li:has(.tick) {
		grid-template-columns: 28px minmax(0, 1fr) 11rem;
	}
	.tick {
		display: grid;
		place-items: center;
		min-height: var(--hit);
	}
	.words {
		padding-top: 10px;
	}
	.words p {
		margin: 0;
		color: var(--text-strong);
		white-space: pre-line;
	}
	.words .warn {
		color: var(--warning);
	}
	.foot {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		justify-content: space-between;
		gap: var(--space-3);
	}
	.foot label {
		display: grid;
		gap: var(--space-1);
		min-width: 12rem;
		font: var(--t-label);
		color: var(--text-2);
	}
	.foot .ui-dialog__actions {
		margin-top: 0;
	}
	@media (max-width: 767px) {
		li {
			grid-template-columns: minmax(0, 1fr);
			gap: var(--space-2);
		}
		li:has(.tick) {
			grid-template-columns: 28px minmax(0, 1fr);
		}
		li:has(.tick) > :global(.ui-field) {
			grid-column: 2;
		}
		.foot {
			flex-direction: column;
			align-items: stretch;
		}
	}
</style>
