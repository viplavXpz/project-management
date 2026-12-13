<script lang="ts">
	/**
	 * More (spec Part 1, a phone): a full-height sheet that starts with the phone's state (calling
	 * on) and Ask (the helper on) (ruling R28: a phone has no sidebar foot), then every group of the
	 * menu, Settings, and the person's Help, Sign out and, in a preview, "Leave the preview" (see
 * `MoreBody`: the middle scrolls, the foot is pinned). A real dialog
	 * (A11Y-3): focus stays inside, Escape and Close close it, focus goes back to More. While it
	 * is open `html[data-dialog-open]` is set (R8), so the bottom bar behind it hides.
	 */
	import type { Snippet } from 'svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import type { NavCounts } from './counts.svelte';
	import type { NavGroup } from './items';
	import MoreBody from './MoreBody.svelte';

	let {
		open = $bindable(false),
		groups,
		settings,
		account,
		person,
		role,
		counts = {},
		problems = 0,
		mode = 'main',
		backHref = '/',
		bar = [],
		setup,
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
		/** In Settings: the settings menu, "Back to app" first. */
		mode?: 'main' | 'settings';
		backHref?: string;
		/** The addresses the bottom bar shows: not repeated in the sheet. */
		bar?: string[];
		/** The setup checklist's block (Task F2, R42). */
		setup?: Snippet<[{ onclose: () => void }]>;
		/** The More button, should the control that opened it be gone. */
		returnFocus?: () => HTMLElement | null | undefined;
	} = $props();

	// The page flag (`html[data-dialog-open]`) is the kit's Dialog's own: released as soon as the
	// sheet starts closing, before the focus goes back to More, which must be drawn again by then.
	function close() {
		open = false;
	}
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
	<MoreBody {groups} {settings} {account} {person} {role} {counts} {problems} {mode} {backHref} {bar} {setup} onclose={close} />
</Dialog>

<style>
	/* Full height on a phone, over the bottom bar (the kit's sheet is a bottom sheet); under the
	   preview banner (`--banner`), which stays above everything, and on the call strip. */
	:global(.ui-dialog.more-sheet) {
		inset: var(--banner) 0 var(--call-space);
		width: 100%;
		max-width: none;
		height: calc(100vh - var(--banner) - var(--call-space));
		height: calc(100dvh - var(--banner) - var(--call-space));
		max-height: none;
		margin: 0;
		border-radius: 0;
		padding: var(--space-4) var(--space-3) calc(var(--space-3) + env(safe-area-inset-bottom));
		/* The middle of the sheet scrolls; its foot is pinned (MoreBody). */
		display: flex;
		flex-direction: column;
		overflow: hidden;
	}
	:global(.ui-overlay.more-sheet) {
		top: var(--banner);
	}
</style>
