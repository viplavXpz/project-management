<script lang="ts">
	import { TOO_MANY_CODES_TEXT, signInWaitText } from '$lib/admin/errors';
	import { onMount } from 'svelte';
	import { goto, invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { postJson } from '$lib/api/client';
	import { safeReturnTo, withFragment } from '$lib/auth/return-to';

	const RESEND_AFTER_SECONDS = 30;

	let challengeId = $state(page.url.searchParams.get('challenge') ?? '');
	let code = $state('');
	let busy = $state(false);
	let message = $state('');
	let notice = $state('');
	let secondsLeft = $state(RESEND_AFTER_SECONDS);
	// Disabled until the page is interactive, so a native submit can never put the code in the URL.
	let ready = $state(false);
	let input: HTMLInputElement | undefined = $state();

	// A fragment on this address (a reload, a link) is kept too.
	let hash = $state('');
	const returnTo = $derived(withFragment(safeReturnTo(page.url.searchParams.get('return_to')), hash));

	/** Where the code went (from the sign-in page, kept in this tab only). */
	let sentTo = $state('');

	function startCountdown() {
		secondsLeft = RESEND_AFTER_SECONDS;
	}

	onMount(() => {
		hash = location.hash;
		ready = true;
		input?.focus();
		try {
			sentTo = JSON.parse(sessionStorage.getItem('xp_signin') ?? 'null')?.identifier ?? '';
		} catch {
			sentTo = '';
		}
		const timer = setInterval(() => {
			if (secondsLeft > 0) secondsLeft -= 1;
		}, 1000);
		return () => clearInterval(timer);
	});

	async function verify() {
		if (busy || code.length !== 6) return;
		busy = true;
		message = '';
		try {
			const res = await postJson(fetch, '/api/auth/code/verify', {
				challenge_id: challengeId,
				code
			});
			if (res.status === 204) {
				await goto(returnTo);
				await invalidateAll();
				return;
			}
			const body =
				res.status === 422 || res.status === 429 ? await res.json().catch(() => null) : null;
			if (res.status === 429 && body?.error === 'rate_limited' && body?.limit === 'signin') {
				// The code was not checked: keep it, so it can be sent again after the wait.
				message = signInWaitText(Number(body.retry_after) || 15);
				input?.focus();
				return;
			}
			message =
				body?.error === 'too_many_attempts'
					? TOO_MANY_CODES_TEXT
					: "That code didn't work. Check it and try again, or ask for a new one.";
			code = '';
			input?.focus();
		} catch {
			message = 'We could not reach the server. Check your connection and try again.';
		} finally {
			busy = false;
		}
	}

	/** Digits only, at most six: works for typing, pasting and one-tap autofill. There is no
	 *  `maxlength`: a pasted "123 456" must reach this before anything is cut off. */
	function onInput() {
		code = code.replace(/\D/g, '').slice(0, 6);
		if (code.length === 6) void verify();
	}

	async function resend() {
		let saved: { identifier: string; channel: string } | null = null;
		try {
			saved = JSON.parse(sessionStorage.getItem('xp_signin') ?? 'null');
		} catch {
			saved = null;
		}
		if (!saved) {
			await goto(`/sign-in?return_to=${encodeURIComponent(returnTo)}`);
			return;
		}
		notice = '';
		message = '';
		const res = await postJson(fetch, '/api/auth/code/request', saved);
		if (res.status === 202) {
			challengeId = (await res.json()).challenge_id;
			// Keep the address bar in step, so a reload checks the code against the new request.
			await goto(
				`/sign-in/code?challenge=${encodeURIComponent(challengeId)}&return_to=${encodeURIComponent(returnTo)}`,
				{ replaceState: true }
			);
			notice = 'We sent a new code.';
			startCountdown();
		} else {
			message = 'Something went wrong. Please try again in a moment.';
		}
	}
</script>

<svelte:head>
	<title>Enter your code · Xperienz</title>
</svelte:head>

<h1>Enter your code</h1>
<p class="muted">
	We sent a 6-digit code{sentTo ? ` to ${sentTo}` : ""}. It works for 10 minutes. If it doesn't arrive, check the
	address or number and ask for a new one.
</p>

<form
	class="card"
	onsubmit={(e) => {
		e.preventDefault();
		void verify();
	}}
>
	<label for="code">6-digit code</label>
	<input
		id="code"
		class="field code"
		bind:this={input}
		bind:value={code}
		oninput={onInput}
		type="text"
		inputmode="numeric"
		autocomplete="one-time-code"
		pattern="[0-9]*"
		aria-describedby="code-help"
	/>
	<p id="code-help" class="muted small">Paste it, type it, or tap the code your phone suggests.</p>
	{#if message}
		<p class="error-text" role="alert">{message}</p>
	{/if}
	{#if notice}
		<p role="status">{notice}</p>
	{/if}
	<button class="btn wide" type="submit" disabled={busy || !ready || code.length !== 6}>Continue</button>
	<button class="btn secondary wide" type="button" disabled={secondsLeft > 0} onclick={resend}>
		{secondsLeft > 0 ? `Resend code in ${secondsLeft}s` : 'Resend code'}
	</button>
</form>

<p><a href={`/sign-in?return_to=${encodeURIComponent(returnTo)}`}>Use a different email or number</a></p>

<style>
	label {
		display: block;
		margin-bottom: var(--space-2);
		color: var(--text-strong);
	}
	.code {
		font-size: 1.6rem;
		letter-spacing: 0.4em;
		text-align: center;
		font-variant-numeric: tabular-nums;
	}
	.small {
		font-size: 0.85rem;
	}
	.wide {
		width: 100%;
		margin-top: var(--space-3);
	}
</style>
