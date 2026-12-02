<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { postJson } from '$lib/api/client';
	import { safeReturnTo, withFragment } from '$lib/auth/return-to';

	let identifier = $state('');
	let busy = $state(false);
	let input: HTMLInputElement | undefined = $state();
	let message = $state('');
	// The button stays disabled until the page is interactive: a native form submit before
	// that would put the person's email or number into the URL.
	let ready = $state(false);
	// The link's #fragment (#plan, #change-…) never reaches the server: carry it through sign-in.
	let hash = $state('');
	onMount(() => {
		hash = location.hash;
		ready = true;
		// Back from the code page ("Use another address"): what was typed is still there.
		try {
			identifier ||= JSON.parse(sessionStorage.getItem('xp_signin') ?? 'null')?.identifier ?? '';
		} catch {
			// Storage can be blocked in in-app browsers.
		}
	});

	const returnTo = $derived(withFragment(safeReturnTo(page.url.searchParams.get('return_to')), hash));
	const notInvited = $derived(page.url.searchParams.get('error') === 'not_invited');
	const googleHref = $derived(`/api/auth/google/start?return_to=${encodeURIComponent(returnTo)}`);

	/** The channel follows from what was typed, as the server decides it: an @ is an email. */
	const byEmail = (value: string) => value.includes('@');

	/** A plausible email or phone number. Checking the format reveals nothing about accounts. */
	function looksSendable(value: string): boolean {
		if (byEmail(value)) return /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]{2,}$/.test(value);
		return /^\+?[\d\s()-]{7,20}$/.test(value) && value.replace(/\D/g, '').length >= 7;
	}

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		message = '';
		const value = identifier.trim();
		if (!looksSendable(value)) {
			message = byEmail(value)
				? 'Enter your email address, like name@company.com.'
				: 'Enter your email address, or your WhatsApp number with the country code, like +91 98765 43210.';
			input?.focus();
			return;
		}
		busy = true;
		try {
			const res = await postJson(fetch, '/api/auth/code/request', {
				identifier: value
			});
			if (res.status === 202) {
				const { challenge_id } = await res.json();
				try {
					sessionStorage.setItem('xp_signin', JSON.stringify({ identifier: value }));
				} catch {
					// Storage can be blocked in in-app browsers: only "resend" is affected.
				}
				await goto(
					`/sign-in/code?challenge=${encodeURIComponent(challenge_id)}&return_to=${encodeURIComponent(returnTo)}`
				);
			} else if (res.status === 400) {
				message = 'Enter an email address or WhatsApp number we can send a code to.';
			} else {
				message = 'Something went wrong. Please try again in a moment.';
			}
		} catch {
			message = 'We could not reach the server. Check your connection and try again.';
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head>
	<title>Sign in · Xperienz</title>
</svelte:head>

<h1>Sign in</h1>

{#if notInvited}
	<p class="error-text" role="alert">That account has no access yet. Ask your contact at the studio to invite you.</p>
{/if}

<form onsubmit={submit} novalidate>
	<label for="identifier">Email or WhatsApp number</label>
	<input
		id="identifier"
		class="input"
		type="text"
		name="identifier"
		autocomplete="username"
		autocapitalize="off"
		spellcheck="false"
		required
		aria-invalid={message ? 'true' : undefined}
		aria-describedby={message ? 'identifier-error' : undefined}
		bind:this={input}
		bind:value={identifier}
		oninput={() => (message = '')}
	/>
	{#if message}
		<p class="error-text" role="alert" id="identifier-error">{message}</p>
	{/if}
	<button class="btn" type="submit" disabled={!ready} aria-disabled={busy ? 'true' : undefined}>{busy ? 'Sending' : 'Send code'}</button>
</form>

<p class="google"><a href={googleHref}>Studio team: sign in with Google</a></p>

<style>
	form {
		display: grid;
		gap: var(--space-1);
		margin-top: var(--space-5);
	}
	label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.btn {
		margin-top: var(--space-3);
	}
	.error-text {
		margin: var(--space-1) 0;
	}
	.google {
		margin: var(--space-6) 0 0;
	}
	.google a {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
	}
</style>
