<!--
	The comment list of the review page, grouped by item with the shown item first.
	- Client: "Your drafts (5): only your team sees these until they are sent", then the sent
	  comments with their status in client words.
	- Studio: the logged feedback ("Logged · not recorded yet") for people who may log, then the
	  sent client comments and the studio's own notes.
	Filters: All / Open / Mine. Keyboard: J and K move between comments, Enter shows the selected
	one on the picture (its frame, its item).
-->
<script lang="ts">
	import type { Fps } from '$lib/media/frames';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import { formatInstant } from '$lib/format';
	import CommentCard from './CommentCard.svelte';
	import type { CommentStore } from './store.svelte';
	import { isStudioComment, isUnsent, type Comment } from './types';

	let {
		store,
		side,
		items,
		shownItem,
		onopen,
		onreopen,
		onlog,
		versionId
	}: {
		store: CommentStore;
		side: 'client' | 'studio';
		/** The version's items in order: the version item id, its name and the file's fps. */
		items: { id: string; name: string; fps: Fps | null }[];
		shownItem: string | null;
		/** Show a comment: switch to its item and seek to its frame. */
		onopen: (c: Comment) => void;
		/** Client: "Still needs work" on an addressed comment opens the composer. */
		onreopen?: (commentId: string) => void;
		/** Studio, Log mode (gate P-1): log "still needs work" on a change this version made. */
		onlog?: (commentId: string) => void;
		/** The version on the page (Log mode offers a check only on what it addressed). */
		versionId?: string;
	} = $props();

	const m = useMutator();
	let filter = $state<'all' | 'open' | 'mine'>('all');
	let list: HTMLDivElement | undefined = $state();

	const OPEN_CLIENT = new Set(['with_studio', 'being_changed', 'reopened', 'draft']);
	const OPEN_STUDIO = new Set(['logged', 'open', 'in_progress', 'reopened']);

	function mine(c: Comment): boolean {
		return isStudioComment(c) ? c.mine : c.mine;
	}
	function open(c: Comment): boolean {
		return isStudioComment(c) ? OPEN_STUDIO.has(c.status) : OPEN_CLIENT.has(c.status);
	}
	const visible = $derived(
		(store.comments as Comment[]).filter((c) => (filter === 'all' ? true : filter === 'open' ? open(c) : mine(c)))
	);

	const order = $derived.by(() => {
		const ids = items.map((i) => i.id);
		if (shownItem && ids.includes(shownItem)) return [shownItem, ...ids.filter((i) => i !== shownItem)];
		return ids;
	});
	/** The item a comment is shown under. A change an earlier version made is shown on the slot it has here. */
	function itemOf(c: Comment) {
		return items.find((i) => i.id === c.item_id) ?? items.find((i) => i.name === c.slot_name);
	}
	function groups(rows: Comment[]) {
		return order
			.map((id) => ({ item: items.find((i) => i.id === id)!, rows: rows.filter((c) => itemOf(c)?.id === id) }))
			.filter((g) => g.rows.length > 0);
	}
	const unsent = $derived(visible.filter(isUnsent));
	const sent = $derived(visible.filter((c) => !isUnsent(c)));
	/** Every comment in the order shown, for J / K. */
	const flat = $derived([...groups(unsent), ...groups(sent)].flatMap((g) => g.rows));
	const conflicted = $derived(new Set(store.conflicts.flatMap((f) => [f.a, f.b])));

	function fpsOf(c: Comment): Fps | null {
		return itemOf(c)?.fps ?? null;
	}

	function select(id: string) {
		store.select(id);
		const c = flat.find((x) => x.id === id);
		if (c) onopen(c);
	}

	function onkeydown(e: KeyboardEvent) {
		const t = e.target as HTMLElement;
		if (t.closest('textarea, input, select')) return;
		if (e.key !== 'j' && e.key !== 'k' && e.key !== 'J' && e.key !== 'K') return;
		if (flat.length === 0) return;
		e.preventDefault();
		const at = flat.findIndex((c) => c.id === store.selected);
		const down = e.key.toLowerCase() === 'j';
		const next = at < 0 ? 0 : Math.min(flat.length - 1, Math.max(0, at + (down ? 1 : -1)));
		const c = flat[next];
		store.select(c.id);
		onopen(c);
		list?.querySelector<HTMLElement>(`[data-comment="${c.id}"] .open`)?.focus();
	}

	function mayDelete(c: Comment): boolean {
		if (isStudioComment(c)) return c.status === 'logged' && store.mayLog;
		return c.status === 'draft' && c.mine;
	}
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="panel-comments" bind:this={list} {onkeydown} data-testid="comment-panel">
	<div class="top">
		<h2 id="comments-title">Comments</h2>
		<div class="filters" role="group" aria-label="Show">
			{#each [['all', 'All'], ['open', 'Open'], ['mine', 'Mine']] as [key, word] (key)}
				<button
					type="button"
					class="btn secondary small"
					aria-pressed={filter === key}
					onclick={() => (filter = key as typeof filter)}>{word}</button
				>
			{/each}
		</div>
	</div>
	<p class="muted small">
		<span class="kbd-hint">J and K move between comments.</span>
		{#if store.lastUpdated}Last updated {formatInstant(store.lastUpdated.toISOString()).split(', ')[1] ?? ''}.{/if}
		{#if store.failed}<span class="error-text">Could not check for new comments; retrying.</span>{/if}
	</p>

	{#if side === 'client' && unsent.length > 0}
		<section aria-labelledby="drafts-title" data-testid="drafts-section">
			<h3 id="drafts-title">Your drafts ({unsent.length}): only your team sees these until they are sent</h3>
			{#each groups(unsent) as g (g.item.id)}
				<h4 class="item">{g.item.name}</h4>
				<ul>
					{#each g.rows as c (c.id)}
						<li>
							<CommentCard
								comment={c}
								{side}
								fps={fpsOf(c)}
								selected={store.selected === c.id}
								conflicted={conflicted.has(c.id)}
								mayHoldBack={store.mayHoldBack}
								mayDelete={mayDelete(c)}
								busy={m.busy}
								onselect={select}
								onhold={(held) => store.holdBack(m, c, held)}
								ondelete={() => store.remove(m, c)}
							/>
						</li>
					{/each}
				</ul>
			{/each}
		</section>
	{/if}

	{#if side === 'studio' && (unsent.length > 0 || store.mayLog)}
		<section aria-labelledby="logged-title" data-testid="logged-section">
			<h3 id="logged-title">Logged · not recorded yet ({unsent.length})</h3>
			{#if unsent.length === 0}
				<p class="muted small">Feedback the client gives on a call or by email: switch on "Log client feedback" and mark it on the picture.</p>
			{/if}
			{#each groups(unsent) as g (g.item.id)}
				<h4 class="item">{g.item.name}</h4>
				<ul>
					{#each g.rows as c (c.id)}
						<li>
							<CommentCard
								comment={c}
								{side}
								fps={fpsOf(c)}
								selected={store.selected === c.id}
								mayDelete={mayDelete(c)}
								busy={m.busy}
								onselect={select}
								ondelete={() => store.remove(m, c)}
							/>
						</li>
					{/each}
				</ul>
			{/each}
		</section>
	{/if}

	<section aria-labelledby="sent-title" data-testid="sent-section">
		<h3 id="sent-title">{side === 'client' ? 'Sent to the studio' : 'Comments'} ({sent.length})</h3>
		{#if sent.length === 0}
			<p class="muted small">{side === 'client' ? 'Nothing sent on this version yet.' : 'No comments on this version yet.'}</p>
		{/if}
		{#each groups(sent) as g (g.item.id)}
			<h4 class="item">{g.item.name}</h4>
			<ul>
				{#each g.rows as c (c.id)}
					<li>
						<CommentCard
							comment={c}
							{side}
							fps={fpsOf(c)}
							selected={store.selected === c.id}
							conflicted={conflicted.has(c.id)}
							projectId={store.project}
							{onreopen}
							{onlog}
							{versionId}
							onchanged={() => store.refresh()}
							onselect={select}
						/>
					</li>
				{/each}
			</ul>
		{/each}
	</section>
</div>

<style>
	.panel-comments {
		display: grid;
		gap: var(--space-3);
	}
	.top {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.top h2 {
		margin: 0;
		font-size: 1.05rem;
	}
	h3 {
		font-size: 0.95rem;
		margin: 0 0 var(--space-2);
	}
	h4.item {
		font-size: 0.85rem;
		margin: var(--space-2) 0 var(--space-1);
		color: var(--text-2);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-2);
	}
	.filters {
		display: flex;
		gap: var(--space-1);
	}
	.btn.small {
		min-height: 44px;
	}
	.small {
		margin: 0;
		font-size: 0.85rem;
	}
	/* P-16: a phone has no J and K keys. */
	@media (pointer: coarse), (max-width: 767px) {
		.kbd-hint {
			display: none;
		}
	}
</style>
