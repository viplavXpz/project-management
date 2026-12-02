<!--
	The items of the version under the picture: thumbnails in one row that scrolls inside its own column
	(M7: it never reaches the comments or the buttons), the shown one always in view. From twelve items:
	"14 of 100" with previous and next, and a grid with comment counts and ticks, to find one by name.
	One tab stop: the arrow keys, Home and End move between items and show the one they land on.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { rovingIndex } from '$lib/media/player';
	import type { MediaKind } from '$lib/media/types';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CHECK, CHEVRON_LEFT, CHEVRON_RIGHT, PLAY } from '$lib/ui/icons';

	interface Item {
		id: string;
		name: string;
		kind: MediaKind;
		thumb?: string | null;
		comments: number;
		approved: boolean;
	}

	let { items, current, label, onselect, onneed }: {
		items: Item[];
		current?: string;
		label: string;
		onselect: (id: string) => void;
		/** These thumbnails are in view: fetch them. */
		onneed: (ids: string[]) => void;
	} = $props();

	const MANY = 12;
	const KIND: Record<MediaKind, string> = { video: 'Video', image: 'Image', model: '3D model', document: 'Document' };
	const index = $derived(Math.max(0, items.findIndex((i) => i.id === current)));
	let strip: HTMLUListElement | undefined = $state();
	let grid = $state(false);
	let show = $state<'all' | 'comments' | 'open'>('all');
	let find = $state('');
	const found = $derived(
		items.filter(
			(i) =>
				(show === 'all' || (show === 'comments' ? i.comments > 0 : !i.approved)) &&
				i.name.toLowerCase().includes(find.trim().toLowerCase())
		)
	);

	// The shown thumbnail is brought into view inside the strip only.
	$effect(() => {
		void current;
		untrack(() => {
			const box = strip;
			const el = box?.children[index] as HTMLElement | undefined;
			if (!box || !el) return;
			const a = el.offsetLeft;
			if (a < box.scrollLeft) box.scrollLeft = a - 8;
			else if (a + el.offsetWidth > box.scrollLeft + box.clientWidth) box.scrollLeft = a + el.offsetWidth - box.clientWidth + 8;
		});
	});

	/** Thumbnails load when they come near the view. */
	function lazy(node: HTMLElement, id: string) {
		if (typeof IntersectionObserver === 'undefined') return onneed([id]);
		const seen = new IntersectionObserver(
			(es) => {
				if (!es.some((e) => e.isIntersecting)) return;
				seen.disconnect();
				onneed([id]);
			},
			{ rootMargin: '200px' }
		);
		seen.observe(node);
		return { destroy: () => seen.disconnect() };
	}

	function onkeydown(e: KeyboardEvent) {
		const buttons = [...(strip?.querySelectorAll('button') ?? [])];
		const at = buttons.indexOf(e.currentTarget as HTMLButtonElement);
		const next = rovingIndex(e.key, at < 0 ? index : at, items.length);
		if (next === null) return;
		e.preventDefault();
		onselect(items[next].id);
		buttons[next]?.focus();
	}
	function step(by: number) {
		const next = items[index + by];
		if (next) onselect(next.id);
	}
</script>

{#snippet picture(i: Item)}
	<span class="thumb" use:lazy={i.id}>
		{#if i.thumb}<img src={i.thumb} alt="" loading="lazy" crossorigin="anonymous" />{/if}
		{#if i.kind === 'video'}<span class="kind"><Icon path={PLAY} size={14} /></span>{:else if i.kind === 'model'}<span class="kind">3D</span>{/if}
		{#if i.approved}<span class="ok"><Icon path={CHECK} size={14} /></span>{/if}
		{#if i.comments > 0}<span class="n num">{i.comments}</span>{/if}
	</span>
{/snippet}
{#snippet spoken(i: Item)}
	<span class="sr-only">{i.name}, {KIND[i.kind]}{i.comments ? `, ${i.comments} ${i.comments === 1 ? 'comment' : 'comments'}` : ''}{i.approved ? ', approved' : ''}</span>
{/snippet}

<nav class="strip" aria-label={label} data-testid="item-strip">
	{#if items.length >= MANY}
		<button type="button" class="btn icon" aria-label="Previous item" aria-disabled={index === 0 ? 'true' : undefined} onclick={() => step(-1)}><Icon path={CHEVRON_LEFT} /></button>
	{/if}
	<ul bind:this={strip}>
		{#each items as i, at (i.id)}
			<li>
				<button
					type="button"
					title={i.name}
					tabindex={at === index ? 0 : -1}
					aria-current={i.id === current ? 'true' : undefined}
					onclick={() => onselect(i.id)}
					{onkeydown}
				>
					{@render picture(i)}{@render spoken(i)}
				</button>
			</li>
		{/each}
	</ul>
	{#if items.length >= MANY}
		<button type="button" class="btn icon" aria-label="Next item" aria-disabled={index === items.length - 1 ? 'true' : undefined} onclick={() => step(1)}><Icon path={CHEVRON_RIGHT} /></button>
		<button type="button" class="btn text all num" onclick={() => (grid = true)} data-testid="open-grid">{index + 1} of {items.length}<span class="sr-only">, show all items</span></button>
	{/if}
</nav>

<Dialog bind:open={grid} title="All items" size="lg" class="items-dialog">
	<div class="tools">
		<input class="input" type="search" aria-label="Find an item" placeholder="Find by name" bind:value={find} />
		<div role="group" aria-label="Show">
			{#each [['all', 'All'], ['comments', 'With comments'], ['open', 'Not approved']] as [key, word] (key)}
				<button type="button" class="chip" aria-pressed={show === key} onclick={() => (show = key as typeof show)}>{word}</button>
			{/each}
		</div>
	</div>
	<ul class="grid">
		{#each found as i (i.id)}
			<li>
				<button
					type="button"
					aria-current={i.id === current ? 'true' : undefined}
					onclick={() => {
						grid = false;
						onselect(i.id);
					}}
				>
					{@render picture(i)}{@render spoken(i)}
					<span class="name" aria-hidden="true">{i.name}</span>
				</button>
			</li>
		{/each}
	</ul>
	{#if found.length === 0}<p>No item matches.</p>{/if}
	<div class="ui-dialog__actions"><button type="button" class="btn quiet" onclick={() => (grid = false)}>Close</button></div>
</Dialog>

<style>
	.strip {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		/* Never wider than its column, however many items. */
		min-width: 0;
		flex: 1 1 0;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.strip ul {
		position: relative;
		display: flex;
		gap: var(--space-2);
		flex: 1 1 0;
		min-width: 0;
		padding: 4px;
		overflow-x: auto;
		scrollbar-width: thin;
	}
	.strip li {
		flex: none;
	}
	li button {
		display: block;
		padding: 0;
		background: none;
		border: 0;
		color: var(--text-strong);
		cursor: pointer;
	}
	.thumb {
		position: relative;
		display: block;
		width: 78px;
		height: 52px;
		overflow: hidden;
		background: var(--surface-3);
	}
	.thumb img {
		display: block;
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	li button[aria-current='true'] .thumb {
		outline: 2px solid var(--text-strong);
		outline-offset: 2px;
	}
	li button:focus-visible {
		outline: none;
	}
	li button:focus-visible .thumb {
		outline: 3px solid var(--focus);
		outline-offset: 1px;
	}
	.kind,
	.ok,
	.n {
		position: absolute;
		display: grid;
		place-items: center;
		min-width: 20px;
		height: 20px;
		padding: 0 4px;
		border-radius: 4px;
		background: rgb(20 20 20 / 0.82);
		color: #fff;
		font: var(--t-tiny);
	}
	.kind {
		left: 3px;
		bottom: 3px;
	}
	.n {
		right: 3px;
		bottom: 3px;
	}
	.ok {
		right: 3px;
		top: 3px;
		color: var(--success);
	}
	.all {
		flex: none;
	}
	.tools {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
		margin-bottom: var(--space-3);
	}
	.tools .input {
		flex: 1 1 12rem;
	}
	.chip {
		min-height: var(--hit);
		padding: 0 var(--space-3);
		background: none;
		border: 1px solid transparent;
		border-radius: var(--radius-input);
		font: var(--t-label);
		color: var(--text-2);
		cursor: pointer;
	}
	.chip[aria-pressed='true'] {
		color: var(--text-strong);
		border-color: var(--control-line);
	}
	.grid {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(116px, 1fr));
		gap: var(--space-4) var(--space-3);
		padding: 4px;
	}
	.grid button,
	.grid .thumb {
		width: 100%;
	}
	.grid .thumb {
		height: 78px;
	}
	.name {
		display: block;
		margin-top: var(--space-1);
		font: var(--t-label);
		text-align: left;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	@media (max-width: 767px) {
		.thumb {
			width: 60px;
			height: 44px;
		}
	}
</style>
