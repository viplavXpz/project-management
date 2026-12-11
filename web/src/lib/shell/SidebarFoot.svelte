<script lang="ts">
	/**
	 * The sidebar's foot (spec Part 1), in this order: the setup checklist's block (while it has
	 * open items: Task F2 fills `setup`), the phone's state (calling on), Ask (the helper on),
	 * Notifications with the unread count, Settings (with the Admin's "2 problems" mark), and the
	 * person's name and role, opening Help, Sign out and, in a preview, "Leave the preview".
	 * Each piece decides for itself whether it shows (the phone, Ask).
	 */
	import type { Snippet } from 'svelte';
	import AskButton from '$lib/assistant/AskButton.svelte';
	import NoticeBell from '$lib/notify/NoticeBell.svelte';
	import PhonePill from '$lib/sales/calls/PhonePill.svelte';
	import Menu from '$lib/ui/Menu.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import { BESIDE_SIDEBAR } from './beside';
	import SidebarItem from './SidebarItem.svelte';
	import { initials, settingsLabel } from './words';

	let {
		folded = false,
		setup,
		settingsHref,
		problems = 0,
		person,
		role,
		account,
		readOnly = false,
		current = false
	}: {
		folded?: boolean;
		/** The setup checklist's block (Task F2), drawn first while it has open items. */
		setup?: Snippet<[{ folded: boolean }]>;
		/** Where Settings opens (the Admin with problems: Health). */
		settingsHref: string;
		/** The Admin's system problems (0 for anyone else): "Settings, 2 problems". */
		problems?: number;
		person: string;
		/** The person's role ("Admin"; the previewed role in a preview); null when none. */
		role: string | null;
		/** The account menu: Help, Sign out, and in a preview "Leave the preview". */
		account: MenuEntry[];
		/** A preview: the bell cannot mark notices read. */
		readOnly?: boolean;
		/** In Settings: Settings is the current place (`aria-current="true"`: its link is not the
		 *  page shown), its problems mark kept. */
		current?: boolean;
	} = $props();

	const who = $derived(role ? `${person}, ${role}` : person);
	const settings = $derived(settingsLabel(problems));
</script>

<div class="foot" class:folded>
	{#if setup}{@render setup({ folded })}{/if}
	<PhonePill row {folded} />
	<AskButton row {folded} />
	<NoticeBell row {folded} {readOnly} />
	<div class="settings">
		<SidebarItem item={{ label: 'Settings', href: settingsHref, icon: 'settings', current }} currentAs="true" view={settings.view} {folded} />
	</div>
	<Menu label={who} items={account} side="right" sideOffset={BESIDE_SIDEBAR} align="end">
		{#snippet trigger({ props })}
			<button {...props} type="button" class="who" class:folded data-testid="account">
				<!-- Initials drawn from data-initials (CSS): the visible text is the name and role (label in name). -->
				<span class="avatar" aria-hidden="true" data-initials={initials(person)}></span>
				{#if !folded}
					<span class="words" aria-hidden="true"><span class="name">{person}</span>{#if role}{' '}<small>{role}</small>{/if}</span>
				{/if}
			</button>
		{/snippet}
	</Menu>
</div>

<style>
	.foot {
		display: flex;
		flex-direction: column;
		gap: 2px;
		margin-top: auto;
		padding-top: var(--space-2);
		border-top: 1px solid var(--border);
	}
	/* As tight as the menu's rows (34 px, R37): the foot's room is the menu's. */
	.foot :global(.ui-navrow) {
		min-height: 34px;
		padding-block: 5px;
	}
	.who {
		display: flex;
		align-items: center;
		gap: 10px;
		width: 100%;
		min-height: var(--hit);
		padding: var(--space-1) 10px;
		border: 0;
		border-radius: var(--radius-input);
		background: transparent;
		color: var(--text-strong);
		font: var(--t-body);
		text-align: left;
		cursor: pointer;
	}
	.who:hover,
	.who[aria-expanded='true'] {
		background: var(--surface-2);
	}
	.who:focus-visible {
		outline-offset: -2px;
	}
	.who.folded {
		justify-content: center;
		padding-inline: 0;
	}
	.avatar {
		display: grid;
		place-items: center;
		flex: none;
		width: 28px;
		height: 28px;
		border-radius: 50%;
		background: var(--surface-3);
		color: var(--text-strong);
		font: var(--t-tiny);
		font-weight: 600;
	}
	.avatar::after {
		content: attr(data-initials);
	}
	.words {
		display: grid;
		min-width: 0;
	}
	.name,
	small {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	small {
		color: var(--text-2);
		font: var(--t-tiny);
	}
</style>
