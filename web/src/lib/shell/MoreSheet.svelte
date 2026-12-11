<script lang="ts">
	/**
	 * More (spec Part 1, a phone): a full-height sheet with every group of the menu, then Settings,
	 * and the person's Help, Sign out and, in a preview, "Leave the preview". A real dialog
	 * (A11Y-3): focus stays inside, Escape and Close close it, focus goes back to More. While it
	 * is open `html[data-dialog-open]` is set (R8), so the bottom bar behind it hides.
	 */
	import Dialog from '$lib/ui/Dialog.svelte';
	import { markDialogOpen } from '$lib/ui/dialog-flag';
	import type { MenuEntry } from '$lib/ui/types';
	import { countView, type NavCounts } from './counts.svelte';
	import type { NavGroup } from './items';
	import SidebarItem from './SidebarItem.svelte';
	import { settingsLabel } from './words';

	let {
		open = $bindable(false),
		groups,
		settings,
		account,
		person,
		role,
		counts = {},
		problems = 0,
		returnFocus
	}: {
		open?: boolean;
		/** `mainGroups(...)`: every group, headings as in the sidebar. */
		groups: NavGroup[];
		/** Where Settings opens. */
		settings: string;
		/** Help, Sign out, and in a preview "Leave the preview" (links or actions). */
		account: MenuEntry[];
		person: string;
		role: string | null;
		counts?: NavCounts;
		/** The Admin's system problems: "Settings, 2 problems". */
		problems?: number;
		/** The More button, should the control that opened it be gone. */
		returnFocus?: () => HTMLElement | null | undefined;
	} = $props();

	const uid = $props.id();

	// The page flag, set while open. Released as soon as the sheet starts closing (before the
	// focus goes back to More, which must be visible again to take it).
	let release: (() => void) | null = null;
	$effect.pre(() => {
		if (open && !release) release = markDialogOpen();
		if (!open && release) {
			release();
			release = null;
		}
	});
	$effect(() => () => {
		release?.();
		release = null;
	});

	function close() {
		release?.();
		release = null;
		open = false;
	}

	const settingsView = $derived(settingsLabel(problems).view);
	type Item = Extract<MenuEntry, { type?: 'item' }>;
	const entries = $derived(account.filter((e): e is Item => !e.type || e.type === 'item'));
</script>

<Dialog
	bind:open
	title="More"
	class="more-sheet"
	{returnFocus}
	onOpenChange={(o) => {
		if (!o) close();
	}}
>
	<div class="sheet" data-testid="more-sheet">
		{#each groups as g, i (i)}
			<section aria-labelledby={g.heading ? `${uid}-g${i}` : undefined}>
				{#if g.heading}<p class="grp" id="{uid}-g{i}">{g.heading}</p>{/if}
				<ul>
					{#each g.items as item (item.id)}
						<li><SidebarItem {item} view={countView(item.count, counts)} onclick={close} /></li>
					{/each}
				</ul>
			</section>
		{/each}
		<div class="rest">
			<SidebarItem item={{ label: 'Settings', href: settings, icon: 'settings', current: false }} view={settingsView} onclick={close} />
		</div>
		<div class="who">
			<p class="name">{person}{#if role}<small>{role}</small>{/if}</p>
			<ul>
				{#each entries as e (e.label)}
					<li>
						{#if e.href}
							<a class="ui-navrow" href={e.href} onclick={close}>{e.label}</a>
						{:else}
							<button
								type="button"
								class="ui-navrow"
								disabled={e.disabled}
								onclick={() => {
									close();
									e.onselect?.();
								}}>{e.label}</button
							>
						{/if}
					</li>
				{/each}
			</ul>
		</div>
		<button type="button" class="btn quiet close" onclick={close}>Close</button>
	</div>
</Dialog>

<style>
	/* Full height on a phone, over the bottom bar (the kit's sheet is a bottom sheet). */
	:global(.ui-dialog.more-sheet) {
		inset: 0;
		width: 100%;
		max-width: none;
		height: 100vh;
		height: 100dvh;
		max-height: none;
		margin: 0;
		border-radius: 0;
		padding: var(--space-4) var(--space-3) calc(var(--space-4) + env(safe-area-inset-bottom));
	}
	.sheet {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.grp {
		margin: 0;
		padding: var(--space-3) 10px var(--space-1);
		color: var(--text-2);
		font: var(--t-tiny);
	}
	ul {
		display: flex;
		flex-direction: column;
		gap: 2px;
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.sheet :global(.ui-navrow) {
		min-height: var(--hit);
	}
	.rest,
	.who {
		margin-top: var(--space-2);
		padding-top: var(--space-2);
		border-top: 1px solid var(--border);
	}
	.name {
		display: grid;
		margin: 0;
		padding: var(--space-1) 10px var(--space-2);
		color: var(--text-strong);
		font: var(--t-strong);
	}
	small {
		color: var(--text-2);
		font: var(--t-tiny);
	}
	.close {
		margin-top: var(--space-4);
		width: 100%;
	}
</style>
