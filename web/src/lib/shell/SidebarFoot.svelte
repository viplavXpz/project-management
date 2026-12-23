<script lang="ts">
	/**
	 * The sidebar's foot (spec Part 1; ruling 8), in this order: the setup checklist's block (while
	 * it has open items: Task F2 fills `setup`), the phone's state (calling on), Ask (the helper
	 * on), then ONE account row: the person's name and role (opening Help, Sign out and, in a
	 * preview, "Leave the preview"), and beside it two icon buttons, Notifications (the bell, with
	 * the unread mark) and Settings (with the Admin's "2 problems" mark). Each piece decides for
	 * itself whether it shows (the phone, Ask). Folded, the row stands as a column of the three.
	 * Inside Settings (`current`) the foot is the account row and the bell only: Settings is where
	 * the person already is, and the setup block and Ask are left out so the menu has the height.
	 */
	import type { Snippet } from 'svelte';
	import AskButton from '$lib/assistant/AskButton.svelte';
	import NoticeBell from '$lib/notify/NoticeBell.svelte';
	import PhonePill from '$lib/sales/calls/PhonePill.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { SETTINGS } from '$lib/ui/icons';
	import Menu from '$lib/ui/Menu.svelte';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import { BESIDE_SIDEBAR } from './beside';
	import { countLabel } from './counts.svelte';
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
		/** In Settings: the foot is the account row and the bell; no Settings button. */
		current?: boolean;
	} = $props();

	const who = $derived(role ? `${person}, ${role}` : person);
	const settings = $derived(settingsLabel(problems));
	const settingsName = $derived(countLabel('Settings', settings.view));
</script>

<div class="foot" class:folded>
	{#if setup && !current}{@render setup({ folded })}{/if}
	<PhonePill row {folded} />
	{#if !current}<AskButton row {folded} />{/if}
	<div class="row" class:folded data-testid="foot-row">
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
		<NoticeBell icon {folded} {readOnly} />
		{#if !current}
			<Tooltip text={settingsName} side="top" delay={200}>
				{#snippet children({ props })}
					<a {...props} href={settingsHref} class="iconbtn" aria-label={settingsName} data-testid="foot-settings" data-marked={settings.view ? '' : undefined}>
						<Icon path={SETTINGS} size={19} />
						{#if settings.view}<span class="mark" aria-hidden="true" data-testid="settings-mark"></span>{/if}
					</a>
				{/snippet}
			</Tooltip>
		{/if}
	</div>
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
	/* One row: the account takes the room, the two icon buttons stand at its end. */
	.row {
		display: flex;
		align-items: center;
		gap: 2px;
	}
	.row.folded {
		flex-direction: column;
		align-items: stretch;
	}
	.row.folded :global(.bell),
	.row.folded .iconbtn {
		align-self: center;
	}
	.who {
		display: flex;
		align-items: center;
		gap: 10px;
		flex: 1 1 auto;
		min-width: 0;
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
		flex: none;
		justify-content: center;
		padding-inline: 0;
	}
	/* Settings: an icon button like the bell beside it (36 px; 44 on a touch screen). */
	.iconbtn {
		position: relative;
		display: inline-flex;
		flex: none;
		align-items: center;
		justify-content: center;
		width: 36px;
		height: 36px;
		border-radius: var(--radius-input);
		color: var(--text-2);
		text-decoration: none;
	}
	.iconbtn:hover {
		background: var(--surface-2);
		color: var(--text-strong);
	}
	/* The Admin's problems: a white dot, like the bell's unread mark; the number is in the name. */
	.mark {
		position: absolute;
		top: 6px;
		right: 6px;
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: var(--text-strong);
	}
	@media (pointer: coarse) {
		.iconbtn {
			width: var(--hit);
			height: var(--hit);
		}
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
	.name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	/* The role whole ("Sales manager", "Artist (limited)"): it wraps to a second line beside the
	   two icon buttons rather than being cut (UI audit 23 Dec, no. 71). */
	small {
		color: var(--text-2);
		font: var(--t-tiny);
		overflow-wrap: anywhere;
	}
</style>
