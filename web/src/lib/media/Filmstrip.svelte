<!--
	The files of a version (a filmstrip): thumbnail, slot name and kind. One tab stop (roving
	tabindex); the arrow keys, Home and End move between items and show the one they land on.
	The shown item has `aria-current`. A column beside the stage on wide screens, a scrolling row
	on phones.
-->
<script lang="ts" module>
	import type { MediaKind } from './types';

	export interface FilmstripItem {
		id: string;
		/** The slot name (clients never see original filenames). */
		name: string;
		kind: MediaKind;
		thumb?: string | null;
	}
</script>

<script lang="ts">
	import { rovingIndex } from './player';

	let {
		items,
		current = $bindable(),
		onselect,
		label = 'Files in this version'
	}: {
		items: FilmstripItem[];
		current?: string;
		onselect?: (id: string) => void;
		label?: string;
	} = $props();

	const KIND_LABEL: Record<MediaKind, string> = {
		video: 'Video',
		image: 'Image',
		model: '3D model',
		document: 'Document'
	};

	let buttons: HTMLButtonElement[] = $state([]);
	const index = $derived(Math.max(0, items.findIndex((i) => i.id === current)));

	function select(i: number, focus: boolean) {
		const item = items[i];
		if (!item) return;
		if (item.id !== current) {
			current = item.id;
			onselect?.(item.id);
		}
		if (focus) buttons[i]?.focus();
	}

	function onkeydown(e: KeyboardEvent) {
		const at = buttons.indexOf(e.currentTarget as HTMLButtonElement);
		const next = rovingIndex(e.key, at < 0 ? index : at, items.length);
		if (next === null) return;
		e.preventDefault();
		select(next, true);
	}
</script>

<nav class="filmstrip" aria-label={label}>
	<ul>
		{#each items as item, i (item.id)}
			<li>
				<button
					type="button"
					bind:this={buttons[i]}
					tabindex={i === index ? 0 : -1}
					aria-current={item.id === current ? 'true' : undefined}
					onclick={() => select(i, false)}
					{onkeydown}
				>
					<span class="thumb" aria-hidden="true">
						{#if item.thumb}
							<img src={item.thumb} alt="" loading="lazy" crossorigin="anonymous" />
						{:else}
							<span class="kind-icon">{KIND_LABEL[item.kind].slice(0, 2)}</span>
						{/if}
					</span>
					<span class="text">
						<span class="name">{item.name}</span>
						<span class="kind">{KIND_LABEL[item.kind]}</span>
					</span>
				</button>
			</li>
		{/each}
	</ul>
</nav>

<style>
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	button {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		width: 100%;
		min-height: var(--hit);
		padding: var(--space-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		background: var(--surface-1);
		color: var(--text);
		text-align: left;
		cursor: pointer;
	}
	button:hover {
		background: var(--surface-2);
	}
	/* The shown item: an accent border and a bold name (not colour alone). */
	button[aria-current='true'] {
		border: 2px solid var(--text-strong);
		background: var(--surface-2);
	}
	button[aria-current='true'] .name {
		font-weight: 700;
		color: var(--text-strong);
	}
	.thumb {
		flex: none;
		width: 64px;
		height: 40px;
		border-radius: 6px;
		overflow: hidden;
		background: var(--surface-3);
		display: flex;
		align-items: center;
		justify-content: center;
	}
	.thumb img {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.kind-icon {
		font-size: 12px;
		color: var(--text-2);
		font-weight: 700;
	}
	.text {
		display: flex;
		flex-direction: column;
		min-width: 0;
	}
	.name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.kind {
		font-size: 13px;
		color: var(--text-2);
	}
	@media (max-width: 767px) {
		ul {
			flex-direction: row;
			overflow-x: auto;
			padding-bottom: var(--space-2);
			scroll-snap-type: x proximity;
		}
		li {
			flex: none;
			width: 11rem;
			scroll-snap-align: start;
		}
	}
</style>
