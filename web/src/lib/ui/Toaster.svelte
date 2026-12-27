<script lang="ts">
	import { tick } from 'svelte';
	import { afterNavigate, onNavigate } from '$app/navigation';
	import Icon from './Icon.svelte';
	import { CHECK, CLOSE, INFO } from './icons';
	import { dismiss, hold, release, toasts, undoToast } from './toast.svelte';
	import { closeOnLink, REMINDER_SLOT, toastCorner, toastLift, toastShift, toastText } from './toast-rules';

	// QA-5: bars at the bottom of the screen (`data-bottom-bar`: the phone's bottom bar, an action
	// bar, the settings Save bar, the call card) must stay usable, so the stack sits above them;
	// so does a card floating at the foot that is not a bar (`data-toast-above`: the needs-email
	// card on a phone), where it stands in the stack's column. A card at the foot beside the stack
	// (`data-toast-beside`: the needs-email card on a wider screen) is stepped round sideways, so the
	// stack keeps its low place (UI round 2, no. 10: it lay over the card's right edge and a Save).
	const BARS = '[data-bottom-bar], [data-toast-above]';
	const BESIDE = '[data-toast-beside]';
	/**
	 * What stands right on a phone's fixed action bar in the page: the few elements just before its
	 * reserved space (`data-bar-space`, drawn only while the bar is fixed), such as the review room's
	 * state line over Withdraw. The stack goes above them too, as above the bar's own note (round 6,
	 * ui 16: "Sent to Arjun" lay over "From Meera, today"). Only those flush with the bar move it,
	 * and only lines: the page's own content ending on the bar (a list, a section taller than a
	 * quarter of the window) stops the look, or it would carry the stack off the top.
	 */
	function onBars(): HTMLElement[] {
		const out: HTMLElement[] = [];
		for (const space of document.querySelectorAll<HTMLElement>('[data-bar-space]')) {
			if (space.offsetHeight === 0) continue;
			let el = space.previousElementSibling;
			for (let i = 0; i < 3 && el instanceof HTMLElement && el.offsetHeight <= window.innerHeight / 4; i++, el = el.previousElementSibling) out.push(el);
		}
		return out;
	}
	let lift = $state(0);
	let shift = $state(0);
	// A form the rep fills in (`data-toast-clear`, the outcome form) is never covered: the stack
	// moves beside it, or to the top over a phone's sheet.
	let corner = $state<'centre' | 'left' | 'top'>('centre');
	let stack = $state<HTMLElement>();
	function measure() {
		const where = toastCorner({
			form: document.querySelector('[data-toast-clear]') !== null,
			stacked: window.matchMedia?.('(max-width: 1023px)').matches ?? false
		});
		corner = where;
		const bars = [...document.querySelectorAll<HTMLElement>(BARS), ...onBars()]
			.map((el) => {
				const r = el.getBoundingClientRect();
				return { top: r.top, bottom: r.bottom, left: r.left, right: r.right, height: r.height, floating: getComputedStyle(el).position === 'fixed' };
			})
			.filter((r) => r.height > 0);
		const c = stack?.getBoundingClientRect();
		// What the phone's keyboard covers (published on <html> while it is up).
		const cover = parseFloat(document.documentElement.style.getPropertyValue('--keyboard-cover')) || 0;
		const up = toastLift(bars, window.innerHeight, 8, c ? { left: c.left, right: c.right } : undefined, cover);
		lift = up;
		// The stack's box with no shift (it is measured where it stands now) and lifted as it will be.
		if (c && toasts.length > 0) {
			const rest = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--space-5')) || 20;
			const bottom = where === 'top' ? c.bottom : window.innerHeight - (up > 0 ? up : rest);
			// The shift drawn now is read from the element (as its box is), never from the state: the
			// effects that measure write it, and reading it there looped.
			const drawn = parseFloat(stack!.style.getPropertyValue('--toast-shift')) || 0;
			const column = { left: c.left - drawn, right: c.right - drawn, top: bottom - c.height, bottom };
			const cards = [...document.querySelectorAll<HTMLElement>(BESIDE)]
				.map((el) => el.getBoundingClientRect())
				.filter((r) => r.height > 0 && r.width > 0)
				.map((r) => ({ left: r.left, right: r.right, top: r.top, bottom: r.bottom }));
			shift = toastShift(column, cards, window.innerWidth);
		} else shift = 0;
	}
	$effect(() => {
		void toasts.length;
		measure();
	});
	// While a toast shows, a bar that appears or changes size a moment later (the page settling
	// after the action) moves the stack too; nothing watches when there is no toast.
	$effect(() => {
		if (toasts.length === 0) return;
		const sizes = new ResizeObserver(measure);
		const watch = () => {
			sizes.disconnect();
			for (const el of [...document.querySelectorAll<HTMLElement>(`${BARS}, ${BESIDE}`), ...onBars()]) sizes.observe(el);
			measure();
		};
		const added = new MutationObserver(watch);
		added.observe(document.body, { childList: true, subtree: true });
		watch();
		return () => {
			added.disconnect();
			sizes.disconnect();
		};
	});
	// The keyboard comes and goes with no resize of the window: look again when the visual viewport
	// changes (after the keyboard flag has published its cover).
	$effect(() => {
		const vv = window.visualViewport;
		if (!vv) return;
		const again = () => requestAnimationFrame(measure);
		vv.addEventListener('resize', again);
		return () => vv.removeEventListener('resize', again);
	});
	onNavigate(() => {
		requestAnimationFrame(measure);
	});

	// A kept toast's link (a call-back reminder's Open) takes it down only once the page has moved
	// there (round 3, ux #4): "Keep editing" on a half-logged outcome stops the move, and the
	// reminder must still be there.
	let opening: { id: number; path: string } | null = null;
	function followed(t: { id: number; keep?: boolean; link?: { href: string } }) {
		const close = closeOnLink(t, location.href);
		if (close.now) dismiss(t.id);
		else opening = { id: t.id, path: close.path };
	}
	afterNavigate((nav) => {
		if (opening && nav.to?.url.pathname === opening.path) dismiss(opening.id);
		opening = null;
	});

	// Where the focus was before it came into a toast (round 5, ux 3): Dismiss and Undo take the
	// toast, and the button with it, away, so the focus goes back there (or to the page's main
	// content when that is gone) instead of falling to the page's body.
	const cameFrom = new Map<number, HTMLElement>();
	function entered(id: number, event: FocusEvent) {
		hold(id);
		const from = event.relatedTarget;
		const box = event.currentTarget as HTMLElement;
		if (from instanceof HTMLElement && !box.contains(from) && !cameFrom.has(id)) cameFrom.set(id, from);
	}
	function giveFocusBack(id: number) {
		const from = cameFrom.get(id);
		cameFrom.delete(id);
		// Only when the focus is still in the toast (or fell to the body with it).
		const now = document.activeElement;
		if (now && now !== document.body && !stack?.contains(now)) return;
		void tick().then(() => {
			const back = from?.isConnected && !from.closest('[inert]') ? from : document.getElementById('main');
			back?.focus({ preventScroll: true });
		});
	}
	function dismissHere(id: number) {
		giveFocusBack(id);
		dismiss(id);
	}
	function undoHere(id: number) {
		giveFocusBack(id);
		undoToast(id);
	}
	$effect(() => {
		// A toast that went by itself forgets where the focus came from.
		const ids = new Set(toasts.map((t) => t.id));
		for (const id of [...cameFrom.keys()]) if (!ids.has(id)) cameFrom.delete(id);
	});

	function keys(event: KeyboardEvent) {
		if (event.key.toLowerCase() !== 'z' || !(event.ctrlKey || event.metaKey) || event.shiftKey || event.altKey) return;
		// In a text field Ctrl+Z is the field's own.
		if ((event.target as Element | null)?.closest?.('input:not([type="checkbox"], [type="radio"]), textarea, select, [contenteditable]')) return;
		if (undoToast()) event.preventDefault();
	}
</script>

<svelte:window onresize={measure} onscroll={measure} onkeydown={keys} />

<!-- Two fixed places, and a third for a call-back reminder (round 4, ux #6). Each keeps its own
     live region from the start, so screen readers announce a change; the buttons are outside the
     live text. -->
<div class="toaster" bind:this={stack} data-corner={corner} style:--toast-lift={lift > 0 ? `${lift}px` : undefined} style:--toast-shift={shift > 0 ? `${shift}px` : undefined}>
	{#each [0, 1, REMINDER_SLOT] as slot (slot)}
		{@const t = toasts.find((x) => x.slot === slot)}
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div
			class={t ? `toast ${t.tone}` : 'off'}
			data-testid={t ? 'toast' : undefined}
			onpointerenter={() => t && hold(t.id)}
			onpointerleave={() => t && release(t.id)}
			onfocusin={(e) => t && entered(t.id, e)}
			onfocusout={() => t && release(t.id)}
		>
			{#if t}<span class="mark"><Icon path={t.tone === 'ok' ? CHECK : INFO} size={18} /></span>{/if}
			<p class="text" role="status" aria-live="polite">{t ? toastText(t) : ''}</p>
			{#if t?.link}
				<a class="btn text" href={t.link.href} onclick={() => followed(t)} data-testid="toast-link">{t.link.label}</a>
			{/if}
			{#if t?.undo}
				<button type="button" class="btn text" onclick={() => undoHere(t.id)}>Undo</button>
			{/if}
			{#if t?.sticky}
				<button type="button" class="btn icon" aria-label="Dismiss" onclick={() => dismissHere(t.id)}><Icon path={CLOSE} size={18} /></button>
			{/if}
		</div>
	{/each}
</div>

<style>
	/* The bottom centre of the page area (beside the sidebar: `--page-left`, `--page-width`; the
	   window under today's top bar), lifted over the bars at the foot (`--toast-lift`). */
	.toaster {
		position: fixed;
		left: calc(var(--page-left) + var(--page-width, calc(100% - var(--page-left))) / 2);
		bottom: var(--toast-lift, var(--space-5));
		/* Stepped right of a card beside it at the foot (`--toast-shift`). */
		transform: translateX(calc(-50% + var(--toast-shift, 0px)));
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		z-index: var(--z-toast);
		width: min(400px, calc(100vw - 2 * var(--space-4)));
		/* The stack never blocks the page; only its buttons take the pointer. */
		pointer-events: none;
	}
	/* Beside the outcome form (a wide screen): bottom left, clear of the right-hand column. */
	.toaster[data-corner='left'] {
		left: calc(var(--page-left) + var(--space-5));
		transform: translateX(var(--toast-shift, 0px));
	}
	.toaster[data-corner='top'] {
		bottom: auto;
		top: var(--space-2);
	}
	/* A sheet has its buttons at the foot of the phone: the toasts go to the top. */
	@media (max-width: 767px) {
		:global(body:has(.ui-dialog, .ui-side)) .toaster {
			bottom: auto;
			top: var(--space-2);
		}
	}
	.off {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
	}
	.toast {
		display: flex;
		gap: var(--space-2);
		align-items: center;
		min-height: 52px;
		padding: var(--space-1) var(--space-1) var(--space-1) var(--space-4);
		border: 1px solid transparent; /* shows in forced colours */
		border-radius: var(--radius-card);
		background: var(--surface-2);
		color: var(--text-strong);
		box-shadow: var(--shadow-float);
		overflow-wrap: anywhere;
		animation: ui-pop-in var(--fast);
	}
	.toast:has(button, a) {
		pointer-events: auto;
	}
	.mark {
		display: flex;
		flex: none;
	}
	.ok .mark {
		color: var(--success);
	}
	.error .mark {
		color: var(--danger);
	}
	.warning .mark {
		color: var(--warning);
	}
	.text {
		flex: 1;
		min-width: 0;
		margin: 0;
		padding: var(--space-2) var(--space-2) var(--space-2) 0;
	}
	.toast .btn.text {
		flex: none;
		text-decoration: none;
		margin: 0 var(--space-2);
	}
</style>
