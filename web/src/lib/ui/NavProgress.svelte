<script lang="ts">
	/**
	 * NavProgress: a thin line across the top of the page area while another page loads, so a press on a link or
	 * a tab is answered at once even when the server takes a second. Nothing shows on a quick
	 * load (under 150 ms) or for a move within the same page (a panel, `#plan`).
	 */
	import { navigating } from '$app/state';

	let busy = $state(false);
	$effect(() => {
		const to = navigating.to?.url;
		const from = navigating.from?.url;
		if (!to || (to.pathname === from?.pathname && to.search === from?.search)) {
			busy = false;
			return;
		}
		const timer = setTimeout(() => (busy = true), 150);
		return () => {
			clearTimeout(timer);
			busy = false;
		};
	});
</script>

<div role="status" class="sr-only">{#if busy}Loading{/if}</div>
{#if busy}<div class="line" aria-hidden="true" data-testid="nav-progress"></div>{/if}

<style>
	/* Across the top of the page area: from the sidebar's edge (`--page-left`), under the phone's
	   top strip and the preview banner (`--top` beside the sidebar); today's top bar keeps it at the
	   window's top. */
	.line {
		position: fixed;
		inset: 0 0 auto var(--page-left);
		z-index: var(--z-toast);
		height: 2px;
		background: var(--text-strong);
		transform-origin: left;
		animation: grow 8s cubic-bezier(0.1, 0.7, 0.2, 1) forwards;
	}
	/* Fast to two thirds, then ever slower: it never claims to be done before the page is. */
	@keyframes grow {
		from {
			transform: scaleX(0);
		}
		20% {
			transform: scaleX(0.6);
		}
		to {
			transform: scaleX(0.95);
		}
	}
	:global(html[data-shell='sidebar']) .line {
		top: var(--top);
	}
	@media (prefers-reduced-motion: reduce) {
		.line {
			animation: none;
			opacity: 0.8;
		}
	}
</style>
