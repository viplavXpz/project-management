<script lang="ts">
	/**
	 * What the More sheet holds (ruling R28), in order: Close at the top right; in Settings "Back to
	 * app" (as the sidebar); the phone's state (calling on) and Ask (the helper on), since a phone
	 * has no sidebar foot; the setup checklist's block (R42, Task F2); every group of the menu;
	 * Settings (current while in Settings); the person with Help, Sign out and, in a preview,
	 * "Leave the preview". `MoreSheet` is the dialog.
	 */
	import type { Snippet } from 'svelte';
	import AskButton from '$lib/assistant/AskButton.svelte';
	import { assistant } from '$lib/assistant/instance';
	import PhonePill from '$lib/sales/calls/PhonePill.svelte';
	import { phone } from '$lib/sales/calls/phone.svelte';
	import { rowLabel } from '$lib/sales/calls/pill';
	import Icon from '$lib/ui/Icon.svelte';
	import { CLOSE } from '$lib/ui/icons';
	import type { MenuEntry } from '$lib/ui/types';
	import { countView, type NavCounts } from './counts.svelte';
	import type { NavGroup } from './items';
	import SidebarItem from './SidebarItem.svelte';
	import { settingsLabel } from './words';

	let {
		groups,
		settings,
		account,
		person,
		role,
		counts = {},
		problems = 0,
		mode = 'main',
		backHref = '/',
		setup,
		onclose
	}: {
		groups: NavGroup[];
		settings: string;
		account: MenuEntry[];
		person: string;
		role: string | null;
		counts?: NavCounts;
		problems?: number;
		/** In Settings the groups are the settings menu: "Back to app" first, Settings current. */
		mode?: 'main' | 'settings';
		/** Settings mode: "Back to app" (`backFromSettings(...)`). */
		backHref?: string;
		/** The setup checklist's block (Task F2; R42: after the phone's state and Ask, before the
		 *  groups); `onclose` closes the sheet when it is followed. */
		setup?: Snippet<[{ onclose: () => void }]>;
		/** A link was followed, an action chosen, or Close pressed. */
		onclose: () => void;
	} = $props();

	const uid = $props.id();
	// The rows draw themselves only when they apply; the block goes with them.
	const tools = $derived((phone.state.calling && rowLabel(phone.state.dock, phone.state.onCall) !== '') || assistant.available);
	const settingsView = $derived(settingsLabel(problems).view);
	type Item = Extract<MenuEntry, { type?: 'item' }>;
	const entries = $derived(account.filter((e): e is Item => !e.type || e.type === 'item'));
</script>

<div class="sheet" data-testid="more-sheet">
	<!-- Top right, on the title's line; the first control, so the sheet opens with the focus on it. -->
	<button type="button" class="btn quiet close" onclick={onclose} data-testid="more-close">
		<Icon path={CLOSE} size={18} />
		Close
	</button>
	{#if mode === 'settings'}
		<div class="back">
			<SidebarItem item={{ label: 'Back to app', href: backHref, icon: 'arrow-left', current: false }} onclick={onclose} />
		</div>
	{/if}
	{#if tools}
		<div class="tools">
			<PhonePill row side="bottom" />
			<!-- The sheet closes first: the helper's panel then takes the focus. -->
			<AskButton row onbeforeopen={onclose} />
		</div>
	{/if}
	{#if setup}{@render setup({ onclose })}{/if}
	{#each groups as g, i (i)}
		<section aria-labelledby={g.heading ? `${uid}-g${i}` : undefined}>
			{#if g.heading}<p class="grp" id="{uid}-g{i}">{g.heading}</p>{/if}
			<ul>
				{#each g.items as item (item.id)}
					<li><SidebarItem {item} view={countView(item.count, counts, problems)} onclick={onclose} /></li>
				{/each}
			</ul>
		</section>
	{/each}
	<div class="rest">
		<SidebarItem item={{ label: 'Settings', href: settings, icon: 'settings', current: mode === 'settings' }} currentAs="true" view={settingsView} onclick={onclose} />
	</div>
	<div class="who">
		<p class="name">{person}{#if role}<small>{role}</small>{/if}</p>
		<ul>
			{#each entries as e (e.label)}
				<li>
					{#if e.href}
						<a class="ui-navrow" href={e.href} onclick={onclose}>{e.label}</a>
					{:else}
						<button
							type="button"
							class="ui-navrow"
							disabled={e.disabled}
							onclick={() => {
								onclose();
								e.onselect?.();
							}}>{e.label}</button
						>
					{/if}
				</li>
			{/each}
		</ul>
	</div>
</div>

<style>
	.sheet {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.tools {
		display: flex;
		flex-direction: column;
		gap: 2px;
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
	/* On the title's line, at the sheet's top right (the dialog box is its containing block). */
	.close {
		position: absolute;
		top: var(--space-2);
		right: var(--space-2);
		min-height: var(--hit);
		min-width: var(--hit);
		gap: var(--space-1);
	}
	.back {
		margin-bottom: var(--space-1);
	}
</style>
