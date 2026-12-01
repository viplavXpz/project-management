<!--
	The comments' marks on the picture: on video only those on the shown frame (or whose range
	contains it); on stills every mark of the item. Each mark is a focusable button named like
	`#12 · Asha: "Make the cap darker"`; the selected one has a 2 px outline and a numbered badge
	(never colour alone). Whole-item comments have no mark on the picture: the list shows them.
-->
<script lang="ts">
	import { fromNorm, type ContentBox } from './anchors';
	import { authorName, isUnsent, type Comment } from './types';

	let {
		comments,
		box,
		frame = null,
		selected = null,
		onselect
	}: {
		comments: Comment[];
		box: ContentBox;
		/** The shown video frame; null for stills. */
		frame?: number | null;
		selected?: string | null;
		onselect: (id: string) => void;
	} = $props();

	function onFrame(c: Comment): boolean {
		if (frame == null) return true;
		const a = c.anchor;
		if (a.range && a.range.length === 2) return frame >= a.range[0] && frame <= a.range[1];
		return a.frame === frame;
	}

	const marks = $derived(comments.filter((c) => (c.anchor.kind === 'point' || c.anchor.kind === 'rect') && onFrame(c)));

	function badge(c: Comment): string {
		return c.number != null ? `#${c.number}` : isUnsent(c) ? ('author' in c ? 'Logged' : 'Draft') : 'Note';
	}

	function name(c: Comment): string {
		const body = c.body.length > 80 ? `${c.body.slice(0, 79)}…` : c.body;
		return `${badge(c)} · ${authorName(c)}: "${body}"`;
	}
</script>

<div class="markers" data-testid="marker-layer">
	{#each marks as c (c.id)}
		{@const a = c.anchor}
		{@const p = fromNorm({ x: a.x ?? 0, y: a.y ?? 0 }, box)}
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
		{/if}
		<button
			type="button"
			class="mark"
			class:selected={c.id === selected}
			class:rect={a.kind === 'rect'}
			style:left={`${p.x}px`}
			style:top={`${p.y}px`}
			aria-label={name(c)}
			aria-pressed={c.id === selected}
			data-testid="mark"
			data-comment={c.id}
			onclick={() => onselect(c.id)}
		>
			<span aria-hidden="true">{c.number ?? (isUnsent(c) ? '•' : '')}</span>
		</button>
	{/each}
</div>

<style>
	/* Above the annotation layer, so a mark stays tappable while marking (P-15); only the marks
	   take pointer events, the rest of the layer lets them through. */
	.markers {
		position: absolute;
		inset: 0;
		pointer-events: none;
		z-index: 2;
	}
	.area {
		position: absolute;
		border: 2px solid #fff;
		outline: 1px solid #000;
		pointer-events: none;
	}
	.area.selected {
		border-color: var(--accent);
		outline: 2px solid #fff;
	}
	.mark {
		position: absolute;
		width: 32px;
		height: 32px;
		margin: -16px 0 0 -16px;
		padding: 0;
		border-radius: 50%;
		border: 2px solid #fff;
		outline: 1px solid #000;
		background: #1a1a1a;
		color: #fff;
		font-size: 0.8rem;
		font-weight: 700;
		pointer-events: auto;
		cursor: pointer;
	}
	.mark.rect {
		margin: -12px 0 0 -12px;
		width: 28px;
		height: 28px;
		border-radius: 6px;
	}
	/* Coarse pointers get a 44 px target. */
	@media (pointer: coarse) {
		.mark,
		.mark.rect {
			width: 44px;
			height: 44px;
			margin: -22px 0 0 -22px;
		}
	}
	.mark.selected {
		background: var(--accent);
		color: var(--on-accent);
		outline: 2px solid #fff;
		outline-offset: 2px;
	}
	.mark:focus-visible {
		outline: 3px solid var(--accent);
		outline-offset: 3px;
	}
</style>
