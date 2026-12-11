<script lang="ts">
	/**
	 * More (spec Part 1, a phone): a full-height sheet that starts with the phone's state (calling
	 * on) and Ask (the helper on) (ruling R28: a phone has no sidebar foot), then every group of the
	 * menu, Settings, and the person's Help, Sign out and, in a preview, "Leave the preview". A real dialog
	 * (A11Y-3): focus stays inside, Escape and Close close it, focus goes back to More. While it
	 * is open `html[data-dialog-open]` is set (R8), so the bottom bar behind it hides.
	 */
	import Dialog from '$lib/ui/Dialog.svelte';
	import { markDialogOpen } from '$lib/ui/dialog-flag';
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
	<MoreBody {groups} {settings} {account} {person} {role} {counts} {problems} onclose={close} />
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
</style>
