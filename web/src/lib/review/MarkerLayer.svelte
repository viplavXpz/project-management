<!--
	The comments' marks on the picture: on video only those on the shown frame (or whose range
	contains it); on stills every mark of the item. A small ring sits on the exact spot and the
	number beside it, so the number never covers what the comment is about (M6). Each number is a
	button named like `4 · Asha: "Make the cap darker"`; the selected one is the inverse and the
	others step back (S8). All fade while a finger is on the picture. Comments without a mark are in
	the list only.
-->
<script lang="ts">
	import { fromNorm, type ContentBox } from './anchors';
	import { authorName, isUnsent, type Comment } from './types';

	let {
		comments,
		box,
		frame = null,
		selected = null,
		numbers,
		pending = null,
		onselect
	}: {
		comments: Comment[];
		box: ContentBox;
		/** The shown video frame; null for stills. */
		frame?: number | null;
		selected?: string | null;
		/** The number shown on each comment (`shownNumbers`). */
		numbers: Map<string, number>;
		/** The mark being written about. */
		pending?: { kind: string; x?: number | null; y?: number | null; w?: number | null; h?: number | null } | null;
		onselect: (id: string) => void;
	} = $props();

	function onFrame(c: Comment): boolean {
		if (frame == null) return true;
		const a = c.anchor;
		if (a.range && a.range.length === 2) return frame >= a.range[0] && frame <= a.range[1];
		return a.frame === frame;
	}

	const marks = $derived(
		comments.filter((c) => !c.whole_version && (c.anchor.kind === 'point' || c.anchor.kind === 'rect') && onFrame(c))
	);
	const focused = $derived(!!selected && marks.some((c) => c.id === selected));

	function name(c: Comment): string {
		const body = c.body.length > 80 ? `${c.body.slice(0, 79)}…` : c.body;
		const what = numbers.get(c.id) ?? 'Note';
		return `${what}${isUnsent(c) ? ', not sent yet' : ''} · ${authorName(c)}: "${body}"`;
	}
	/** The number goes to the side with room. */
	const side = (x: number, y: number) => ({ left: x > 0.9, below: y < 0.1 });
</script>

<div class="markers" class:focused data-testid="marker-layer">
	{#each marks as c (c.id)}
		{@const a = c.anchor}
		{@const p = fromNorm({ x: a.x ?? 0, y: a.y ?? 0 }, box)}
		{@const s = side(a.x ?? 0, a.y ?? 0)}
		{#if a.kind === 'rect'}
			<div
				class="area"
				class:selected={c.id === selected}
				aria-hidden="true"
				style:left={`${p.x}px`}
				style:top={`${p.y}px`}
				style:width={`${(a.w ?? 0) * box.width}px`}
				style:height={`${(a.h ?? 0) * box.height}px`}
			></div>
		{:else}
			<span class="spot" class:selected={c.id === selected} aria-hidden="true" style:left={`${p.x}px`} style:top={`${p.y}px`}></span>
		{/if}
		<button
			type="button"
			class="mark"
			class:selected={c.id === selected}
			class:left={s.left}
			class:below={s.below}
			style:left={`${p.x}px`}
			style:top={`${p.y}px`}
			aria-label={name(c)}
			aria-pressed={c.id === selected}
			data-testid="mark"
			data-comment={c.id}
			onclick={() => onselect(c.id)}
		>
			<span aria-hidden="true">{numbers.get(c.id) ?? ''}</span>
		</button>
	{/each}
	{#if pending && (pending.kind === 'point' || pending.kind === 'rect')}
		{@const p = fromNorm({ x: pending.x ?? 0, y: pending.y ?? 0 }, box)}
		{#if pending.kind === 'rect'}
			<div
				class="area selected"
				data-testid="pending-mark"
				style:left={`${p.x}px`}
				style:top={`${p.y}px`}
				style:width={`${(pending.w ?? 0) * box.width}px`}
				style:height={`${(pending.h ?? 0) * box.height}px`}
			></div>
		{:else}
			<span class="spot selected" data-testid="pending-mark" style:left={`${p.x}px`} style:top={`${p.y}px`}></span>
		{/if}
	{/if}
</div>

<style>
	/* Only the numbers take the pointer; the rest of the picture stays free to tap. */
	.markers {
		position: absolute;
		inset: 0;
		overflow: hidden;
		pointer-events: none;
		z-index: 2;
		transition: opacity var(--fast);
	}
	:global([data-touching]) .markers {
		opacity: 0.2;
	}
	.focused > :not(.selected) {
		opacity: 0.45;
	}
	.area {
		position: absolute;
		border: 2px solid #fff;
		outline: 1px solid #000;
		pointer-events: none;
		/* The numbers say where; the box is strong only for the comment someone is on. */
		opacity: 0.55;
	}
	.area.selected {
		opacity: 1;
		border-width: 3px;
		outline: 2px solid #000;
	}
	.spot {
		position: absolute;
		width: 10px;
		height: 10px;
		margin: -5px 0 0 -5px;
		border-radius: 50%;
		border: 2px solid #fff;
		outline: 1px solid #000;
	}
	.spot.selected {
		width: 14px;
		height: 14px;
		margin: -7px 0 0 -7px;
		outline-width: 2px;
	}
	.mark {
		--size: 26px;
		--target: var(--hit);
		position: absolute;
		display: grid;
		place-items: center;
		width: var(--target);
		height: var(--target);
		/* The number's lower left corner touches the spot. */
		margin: calc(-1 * (var(--target) + var(--size)) / 2 - 3px) 0 0 calc((var(--size) - var(--target)) / 2 + 3px);
		padding: 0;
		border: 0;
		background: none;
		pointer-events: auto;
		cursor: pointer;
	}
	.mark.left {
		margin-left: calc(-1 * (var(--target) + var(--size)) / 2 - 3px);
	}
	.mark.below {
		margin-top: calc((var(--size) - var(--target)) / 2 + 3px);
	}
	/* Marks stand close together: a mouse is exact enough for a smaller target (WCAG 2.5.8: 24 px). */
	@media (pointer: fine) {
		.mark {
			--target: 28px;
		}
	}
	.mark span {
		display: grid;
		place-items: center;
		min-width: var(--size);
		height: var(--size);
		padding: 0 5px;
		border-radius: 999px;
		border: 2px solid #fff;
		outline: 1px solid #000;
		background: #141414;
		color: #fff;
		font: var(--t-tiny);
		font-weight: 600;
	}
	/* The selected mark is the inverse: white with a dark ring. No colour touches the picture. */
	.mark.selected {
		z-index: 1;
	}
	.mark.selected span {
		background: #fff;
		color: #141414;
		border-color: #141414;
		outline: 2px solid #fff;
	}
	.mark:focus-visible {
		outline: none;
	}
	.mark:focus-visible span {
		outline: 3px solid #fff;
		outline-offset: 2px;
		box-shadow: 0 0 0 2px #141414;
	}
</style>
