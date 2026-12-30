<script lang="ts">
	import { TOO_MANY_CODES_TEXT, signInWaitText } from '$lib/admin/errors';
	import { NO_CODE_WAIT_TEXT, signInWords } from '$lib/auth/sign-in-tab';
	import { onMount, tick } from 'svelte';
	import { goto, invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { postJson } from '$lib/api/client';
	import { safeReturnTo, withFragment } from '$lib/auth/return-to';

	const RESEND_AFTER_SECONDS = 30;
	/** How long a code works (the server's code lifetime). */
	const CODE_MINUTES = 10;

	let challengeId = $state(page.url.searchParams.get('challenge') ?? '');
	let code = $state('');
	let busy = $state(false);
	let message = $state('');
	let notice = $state('');
	/** The code was not checked (no network, a wait): it is kept, so it can be sent again by hand. */
	let again = $state(false);
	let secondsLeft = $state(RESEND_AFTER_SECONDS);
	// Disabled until the page is interactive, so a native submit can never put the code in the URL.
	let ready = $state(false);
	let input: HTMLInputElement | undefined = $state();

	// A fragment on this address (a reload, a link) is kept too.
	let hash = $state('');
	const returnTo = $derived(withFragment(safeReturnTo(page.url.searchParams.get('return_to')), hash));

	/** Where the code went (from the sign-in page, kept in this tab only). */
	let sentTo = $state('');
	/** When the current code was asked for: after its lifetime, a failed code is most likely
	 *  an old one, so the page says so (the server's answer stays the same for both). */
	let askedAt = $state(Date.now());
	let now = $state(Date.now());
	const mayHaveRunOut = $derived(now - askedAt >= CODE_MINUTES * 60_000);
	let resendButton: HTMLButtonElement | undefined = $state();

	function startCountdown() {
		secondsLeft = RESEND_AFTER_SECONDS;
	}

	onMount(() => {
		hash = location.hash;
		ready = true;
		input?.focus();
		try {
			const saved = JSON.parse(sessionStorage.getItem('xp_signin') ?? 'null');
			sentTo = saved?.identifier ?? '';
			if (typeof saved?.at === 'number' && saved.at <= Date.now()) askedAt = saved.at;
		} catch {
			sentTo = '';
		}
		const timer = setInterval(() => {
			if (secondsLeft > 0) secondsLeft -= 1;
			now = Date.now();
		}, 1000);
		return () => clearInterval(timer);
	});

	async function verify() {
		if (busy) return;
		if (code.length !== 6) {
			message = 'Enter all 6 digits.';
			input?.focus();
			return;
		}
		busy = true;
		message = '';
		notice = '';
		again = false;
		try {
			const res = await postJson(fetch, '/api/auth/code/verify', {
				challenge_id: challengeId,
				code
			});
			if (res.status === 204) {
				try {
					sessionStorage.removeItem('xp_signin');
				} catch {
					// Nothing was kept then.
				}
				await goto(returnTo);
				await invalidateAll();
				return;
			}
			const body =
				res.status === 422 || res.status === 429 ? await res.json().catch(() => null) : null;
			if (res.status === 429 && body?.error === 'rate_limited' && body?.limit === 'signin') {
				// The code was not checked: keep it, so it can be sent again after the wait.
				message = signInWaitText(Number(body.retry_after) || 15);
				again = true;
				input?.focus();
				return;
			}
			if (res.status >= 500) {
				message = 'Something went wrong. Please try again in a moment.';
				again = true;
				return;
			}
			// A new code is offered at once, without the usual wait.
			secondsLeft = 0;
			code = '';
			if (body?.error === 'too_many_attempts') {
				message = TOO_MANY_CODES_TEXT;
				input?.focus();
			} else if (mayHaveRunOut) {
				// The same answer from the server; past the code's lifetime the likely cause is age.
				message = `This code may have run out (codes work for ${CODE_MINUTES} minutes). Send a new one.`;
				await tick();
				resendButton?.focus();
			} else {
				message = "That code didn't work. Check it and try again, or ask for a new one.";
				input?.focus();
			}
		} catch {
			message = 'We could not reach the server. Check your connection and try again.';
			again = true;
		} finally {
			busy = false;
		}
	}

	/** Digits only, at most six: works for typing, pasting and one-tap autofill. There is no
	 *  `maxlength`: a pasted "123 456" must reach this before anything is cut off. */
	function onInput() {
		code = code.replace(/\D/g, '').slice(0, 6);
		again = false;
		if (message === 'Enter all 6 digits.') message = '';
		if (code.length === 6) void verify();
	}

	async function resend() {
		let saved: { identifier: string; at?: number } | null = null;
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
		try {
			const res = await postJson(fetch, '/api/auth/code/request', { identifier: saved.identifier });
			if (res.status !== 202) throw new Error(String(res.status));
			challengeId = (await res.json()).challenge_id;
			askedAt = Date.now();
			now = askedAt;
			try {
				sessionStorage.setItem('xp_signin', JSON.stringify({ identifier: saved.identifier, at: askedAt }));
			} catch {
				// Storage can be blocked: the clock starts from this page then.
			}
			// Keep the address bar in step, so a reload checks the code against the new request.
			await goto(
				`/sign-in/code?challenge=${encodeURIComponent(challengeId)}&return_to=${encodeURIComponent(returnTo)}`,
				{ replaceState: true }
			);
			notice = 'We sent a new code. Only the newest one works.';
			code = '';
			startCountdown();
			input?.focus();
		} catch {
			message = 'The code was not sent. Check your connection and try again.';
		}
	}
</script>

<svelte:head>
	<title>Enter your code · Xperienz</title>
</svelte:head>

<h1>Enter your code</h1>
<p class="to">We sent it {#if sentTo}to <strong>{sentTo}</strong>{:else}to the address you gave{/if}.</p>

<form
	onsubmit={(e) => {
		e.preventDefault();
		void verify();
	}}
>
	<label for="code">6-digit code</label>
	<input
		id="code"
		class="input code"
		bind:this={input}
		bind:value={code}
		oninput={onInput}
		type="text"
		inputmode="numeric"
		autocomplete="one-time-code"
		pattern="[0-9]*"
		aria-invalid={message ? 'true' : undefined}
		aria-describedby={message ? 'code-hint code-error' : 'code-hint'}
	/>
	<p class="hint" id="code-hint">
		{mayHaveRunOut && !message
			? `This code may have run out. Codes work for ${CODE_MINUTES} minutes: send a new one.`
			: `Codes work for ${CODE_MINUTES} minutes.`}
	</p>
	{#if message}
		<p class="error-text" role="alert" id="code-error">{message}</p>
	{/if}
	<p role="status">{busy ? 'Checking the code' : notice}</p>
	<!-- Six digits send themselves; the button is only for a code that did not get there. -->
	{#if again}
		<button class="btn" type="submit" disabled={!ready} aria-disabled={busy ? 'true' : undefined}>Try again</button>
	{/if}
	<button class="btn text" type="button" bind:this={resendButton} disabled={!ready || (secondsLeft > 0 && !mayHaveRunOut)} onclick={resend}>
		{mayHaveRunOut ? 'Send a new code' : secondsLeft > 0 ? `Send again in ${secondsLeft}s` : 'Send again'}
	</button>
</form>

<p>{NO_CODE_WAIT_TEXT} Use the address your invitation came to. An invitation lasts 7 days; after that, ask the person who invited you for a new one.</p>
<p><a href={`/sign-in?return_to=${encodeURIComponent(returnTo)}`}>{signInWords(page.data.options?.whatsapp === true).another}</a></p>

<style>
	.to strong {
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	form {
		display: grid;
		justify-items: start;
		gap: var(--space-1);
		margin-top: var(--space-5);
	}
	label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.code {
		min-height: 60px;
		/* 16px or more: iOS does not zoom in. */
		font-size: 26px !important;
		letter-spacing: 0.3em;
		text-align: center;
		font-variant-numeric: tabular-nums;
	}
	form p {
		margin: 0;
	}
	.hint {
		color: var(--text-2);
		font: var(--t-label);
		font-weight: 400;
	}
	.btn:not(.text) {
		width: 100%;
	}
	.btn.text {
		padding: 0;
	}
	p a {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
	}
</style>
