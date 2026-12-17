<script lang="ts">
	import { browser } from '$app/env';
	import Brand from '$lib/ui/Brand.svelte';

	let { data, children } = $props();

	const KEY = 'xp_inapp_hint_dismissed';
	let dismissed = $state(browser ? sessionStorage.getItem(KEY) === '1' : false);

	function dismiss() {
		dismissed = true;
		try {
			sessionStorage.setItem(KEY, '1');
		} catch {
			// Storage can be blocked in in-app browsers: the hint just comes back next time.
		}
	}
</script>

<div class="shell">
	{#if data.inApp && !dismissed}
		<div class="hint" role="note" data-testid="inapp-hint">
			<span>For the best experience, open in Chrome/Safari.</span>
			<button type="button" class="btn quiet" onclick={dismiss}>Dismiss</button>
		</div>
	{/if}
	<div class="split">
		<aside class="art">
			<p class="logo"><Brand size={40} /></p>
			<div>
				<h2>Xperienz client portal</h2>
				<p>Films made with you, step by step. Review drafts, follow your project and approve in one place.</p>
			</div>
		</aside>
		<main class="form">
			<div class="center">
				<p class="logo small"><Brand size={40} /></p>
				<p class="tagline small">Xperienz client portal: review and approve your films.</p>
				{@render children()}
			</div>
		</main>
	</div>
</div>

<style>
	.shell {
		display: flex;
		flex-direction: column;
		min-height: 100dvh;
	}
	.hint {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
		background: var(--surface-3);
		border-bottom: 1px solid var(--border);
		color: var(--text-strong);
	}
	.hint .btn {
		min-height: var(--hit);
		padding: 0 var(--space-4);
	}
	.split {
		flex: 1;
		display: grid;
		grid-template-columns: 1.1fr 1fr;
		min-width: 0;
	}
	.art {
		display: flex;
		flex-direction: column;
		justify-content: space-between;
		gap: var(--space-6);
		padding: var(--space-7);
		color: var(--text-strong);
		background:
			radial-gradient(120% 90% at 20% 10%, color-mix(in srgb, var(--tone-orange) 55%, transparent), transparent 55%),
			radial-gradient(90% 80% at 90% 100%, color-mix(in srgb, var(--tone-orange) 25%, transparent), transparent 60%),
			linear-gradient(160deg, color-mix(in srgb, var(--tone-orange) 14%, var(--bg)), var(--bg) 70%);
	}
	.art h2 {
		margin: 0;
		max-width: 14ch;
		font-size: 34px;
		line-height: 1.15;
		color: var(--text-strong);
	}
	.art p {
		margin: var(--space-2) 0 0;
		max-width: 36ch;
		color: var(--text);
	}
	.art .logo {
		margin: 0;
		color: var(--text-strong);
		font: var(--t-head);
	}
	/* The content starts at a fixed height, not centred: switching tabs changes its height, and a
	   centred block would move the tabs up and down. */
	.form {
		display: flex;
		flex-direction: column;
		justify-content: flex-start;
		min-width: 0;
		padding: max(var(--space-6), 28vh) var(--space-5) var(--space-6);
	}
	.center {
		width: 100%;
		max-width: 26rem;
		min-width: 0;
		margin: 0 auto;
	}
	.tagline.small {
		display: none;
		margin: calc(-1 * var(--space-3)) 0 var(--space-5);
		color: var(--text-2);
	}
	.logo.small {
		display: none;
		color: var(--text-strong);
		font: var(--t-head);
		margin: 0 0 var(--space-5);
	}
	/* A phone: no brand panel; the logo sits above the content, which starts at the top (keyboard). */
	@media (max-width: 767px) {
		.split {
			grid-template-columns: minmax(0, 1fr);
		}
		.art {
			display: none;
		}
		.form {
			justify-content: flex-start;
			padding: var(--space-5) var(--space-4);
		}
		.logo.small,
		.tagline.small {
			display: block;
		}
	}
</style>
