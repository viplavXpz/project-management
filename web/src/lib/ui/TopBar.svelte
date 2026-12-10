<script lang="ts">
	import { scrollHint } from './scroll-hint';
	/**
	 * TopBar: the one header row, at every width. The app layout draws it on every page; a page
	 * never does. A page that needs the room (the review) returns `topBar` from its load and gets
	 * the 48 px form with Back and its own name instead of the menu:
	 *
	 * ```ts
	 * return { topBar: { title: 'Hero film', back: { label: 'Alpha', href: `/projects/${id}` } } };
	 * ```
	 */
	import type { Snippet } from 'svelte';
	import Brand from './Brand.svelte';
	import Icon from './Icon.svelte';
	import Menu from './Menu.svelte';
	import { BACK, CHEVRON_DOWN } from './icons';
	import type { MenuEntry } from './types';

	let { links = [], person, account, phone, ask, bell, focused, mark = '' }: {
		/** At most 4; the current one is light with a white line. */
		links?: { label: string; href: string; current: boolean; wide?: boolean }[];
		/** The signed-in person's name. */
		person: string;
		/** The account menu's items. */
		account: MenuEntry[];
		/** The phone's state (Ready, On call) for a rep, beside the bell, never over the page. */
		phone?: Snippet;
		/** The AI helper's Ask button, just before the bell. */
		ask?: Snippet;
		bell?: Snippet;
		/** The page's own head instead of the menu. */
		focused?: App.PageData['topBar'];
		/** Something needs this person in the account menu (Admin, 2 problems): a dot on the initials,
		 *  and these words added to the menu's name. */
		mark?: string;
	} = $props();

	const initials = $derived(
		person
			.trim()
			.split(/\s+/)
			.filter((_, i, all) => i === 0 || i === all.length - 1)
			.map((w) => [...w][0] ?? '')
			.join('')
			.toUpperCase()
	);
</script>

<header class="top" class:focused data-testid="top-bar">
	{#if focused}
		<a class="back" href={focused.back.href} aria-label="Back to {focused.back.label}"><Icon path={BACK} /></a>
		<p class="title"><span class="from">{focused.back.label}</span><span class="name">{focused.title}</span></p>
		{#if focused.version}
			{#if focused.version.others.length > 0}
				<Menu
					label="{focused.version.label}, other versions"
					items={focused.version.others.map((v) => ({ label: v.note ? `${v.label}, ${v.note}` : v.label, href: v.href }))}
				>
					{#snippet trigger({ props })}
						<button {...props} type="button" class="btn icon version" data-testid="version-menu">{focused.version!.label} <Icon path={CHEVRON_DOWN} size={16} /></button>
					{/snippet}
				</Menu>
			{:else}
				<p class="version">{focused.version.label}</p>
			{/if}
		{/if}
	{:else}
		<a class="brand" href="/" aria-label="Xperienz"><Brand size={26} /></a>
		{#if links.length}
			<nav aria-label="Main" use:scrollHint>
				{#each links as l (l.href)}
					<a href={l.href} class:wide={l.wide} aria-current={l.current ? 'page' : undefined}>{l.label}</a>
				{/each}
			</nav>
		{/if}
	{/if}
	<div class="end">
		{@render phone?.()}
		{@render ask?.()}
		{@render bell?.()}
		<Menu label="{initials}, account of {person}{mark ? `, ${mark}` : ''}" items={account} align="end">
			{#snippet trigger({ props })}
				<button {...props} type="button" class="btn icon" data-testid="account"><span class="initials">{initials}{#if mark}<span class="dot" data-testid="account-mark"></span>{/if}</span></button>
			{/snippet}
		</Menu>
	</div>
</header>

<style>
	.top {
		/* Stays at the top while the page scrolls: the way to every other page is always there. */
		position: sticky;
		top: 0;
		z-index: var(--z-sticky);
		display: flex;
		align-items: center;
		gap: var(--space-5);
		height: var(--top);
		padding: 0 var(--space-5);
		border-bottom: 1px solid var(--border);
		background: var(--bg);
	}
	/* While previewing as someone, the banner is what stays at the top. */
	:global(.previewing) > .top {
		position: static;
	}
	.focused {
		height: 48px;
		gap: var(--space-2);
		padding-left: var(--space-2);
	}
	a {
		display: inline-flex;
		align-items: center;
		height: 100%;
		min-width: var(--hit);
		color: var(--text-2);
		text-decoration: none;
		white-space: nowrap;
	}
	a:hover,
	nav a[aria-current] {
		color: var(--text-strong);
	}
	.brand {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	nav {
		display: flex;
		gap: var(--space-5);
		height: 100%;
		min-width: 0;
	}
	nav a {
		justify-content: center;
	}
	nav a[aria-current] {
		box-shadow: inset 0 -2px var(--text-strong);
	}
	nav a:focus-visible,
	.brand:focus-visible {
		outline-offset: -2px;
	}
	.back {
		justify-content: center;
		flex: none;
	}
	/* The project's name stands before the page's, small above it on a phone (S9). */
	.from {
		font: var(--t-body);
		color: var(--text-2);
		margin-right: var(--space-3);
	}
	.version {
		flex: none;
		width: auto;
		margin: 0;
		margin-left: var(--space-2);
		white-space: nowrap;
		font: var(--t-body);
		color: var(--text-strong);
	}
	button.version {
		padding: 0 var(--space-2);
	}
	.title {
		min-width: 0;
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.end {
		display: flex;
		align-items: center;
		flex: none;
		margin-left: auto;
	}
	.initials {
		position: relative;
		display: grid;
		place-items: center;
		width: 32px;
		height: 32px;
		border-radius: 50%;
		background: var(--surface-3);
		color: var(--text-strong);
		font: var(--t-tiny);
	}
	/* Something needs this person: a white dot, never colour alone (the menu says what). */
	.dot {
		position: absolute;
		top: -2px;
		right: -2px;
		width: 10px;
		height: 10px;
		border-radius: 50%;
		background: var(--text-strong);
		border: 2px solid var(--bg);
	}
	@media (max-width: 767px) {
		.from,
		.name {
			display: block;
			margin: 0;
			overflow: hidden;
			text-overflow: ellipsis;
		}
		.from {
			font: var(--t-tiny);
		}
		.title {
			line-height: 1.25;
		}
	}
	/* One row on a phone: the menu's first entry is already the way home, so the name goes. */
	@media (max-width: 767px) {
		.top {
			gap: var(--space-4);
			padding: 0 var(--space-2) 0 var(--space-4);
		}
		.focused {
			padding-left: 0;
			gap: 0;
		}
		/* Links keep their full size: when they don't fit, the row scrolls (with a fading edge)
		   instead of squeezing them. */
		nav {
			gap: var(--space-3);
			overflow-x: auto;
			scrollbar-width: none;
		}
		nav a {
			flex: none;
		}
		nav:global([data-more-right]) {
			mask-image: linear-gradient(to right, #000 calc(100% - 32px), transparent);
		}
		nav:global([data-more-left]) {
			mask-image: linear-gradient(to left, #000 calc(100% - 32px), transparent);
		}
		nav:global([data-more-left][data-more-right]) {
			mask-image: linear-gradient(to right, transparent, #000 32px, #000 calc(100% - 32px), transparent);
		}
		/* The menu bar needs the room: the logo mark stays, the name goes. */
		.brand:has(+ nav) :global(.ui-brand > span) {
			display: none;
		}
		.brand:has(+ nav) {
			min-width: var(--hit);
			justify-content: center;
		}
	}
	/* The phone's top bar has room for three: Admin is in the account menu there. */
	@media (max-width: 767px) {
		a.wide {
			display: none;
		}
	}
</style>
