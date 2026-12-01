<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { postJson } from '$lib/api/client';
	import { safeReturnTo, withFragment } from '$lib/auth/return-to';

	let identifier = $state('');
	let channel = $state<'email' | 'whatsapp'>('email');
	let busy = $state(false);
	let message = $state('');
	// The button stays disabled until the page is interactive: a native form submit before
	// that would put the person's email or number into the URL.
	let ready = $state(false);
	// The link's #fragment (#plan, #change-…) never reaches the server: carry it through sign-in.
	let hash = $state('');
	onMount(() => {
		hash = location.hash;
		ready = true;
	});

	const returnTo = $derived(withFragment(safeReturnTo(page.url.searchParams.get('return_to')), hash));
	const notInvited = $derived(page.url.searchParams.get('error') === 'not_invited');
	const googleHref = $derived(`/api/auth/google/start?return_to=${encodeURIComponent(returnTo)}`);

	/** Pick the channel from what was typed; the person can still change it. */
	function guessChannel() {
		const v = identifier.trim();
		if (v.includes('@')) channel = 'email';
		else if (/^[+\d\s()-]{6,}$/.test(v)) channel = 'whatsapp';
	}

	/** A plausible email or phone number. Checking the format reveals nothing about accounts. */
	function looksSendable(value: string, via: 'email' | 'whatsapp'): boolean {
		if (via === 'email') return /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]{2,}$/.test(value);
		return /^\+?[\d\s()-]{7,20}$/.test(value) && value.replace(/\D/g, '').length >= 7;
	}

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		message = '';
		const value = identifier.trim();
		if (!looksSendable(value, channel)) {
			message =
				channel === 'email'
					? 'Enter your email address, like name@company.com.'
					: 'Enter your WhatsApp number with the country code, like +91 98765 43210.';
			return;
		}
		busy = true;
		try {
			const res = await postJson(fetch, '/api/auth/code/request', {
				identifier: identifier.trim(),
				channel
			});
			if (res.status === 202) {
				const { challenge_id } = await res.json();
				try {
					sessionStorage.setItem('xp_signin', JSON.stringify({ identifier: identifier.trim(), channel }));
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
	<p class="error-text" role="alert">
		That account isn't set up for access yet. Ask your studio contact to invite you.
	</p>
{/if}

<section class="card block" aria-labelledby="studio-h">
	<h2 id="studio-h">Studio team</h2>
	<a class="btn secondary wide" href={googleHref}>Continue with Google</a>
</section>

<section class="card block" aria-labelledby="client-h">
	<h2 id="client-h">Clients and freelancers</h2>
	<form onsubmit={submit} novalidate>
		<label for="identifier">Email or WhatsApp number</label>
		<input
			id="identifier"
			class="field"
			type="text"
			name="identifier"
			autocomplete="username"
			autocapitalize="off"
			spellcheck="false"
			required
			aria-invalid={message ? 'true' : undefined}
			aria-describedby={message ? 'identifier-error' : undefined}
			bind:value={identifier}
			oninput={guessChannel}
		/>
		<fieldset>
			<legend>Send the code by</legend>
			<label class="choice"><input type="radio" name="channel" value="email" bind:group={channel} /> Email</label>
			<label class="choice"
				><input type="radio" name="channel" value="whatsapp" bind:group={channel} /> WhatsApp</label
			>
		</fieldset>
		{#if message}
			<p class="error-text" role="alert" id="identifier-error">{message}</p>
		{/if}
		<button class="btn wide" type="submit" disabled={busy || !ready}>Send me a code</button>
	</form>
</section>

<style>
	.block {
		margin-bottom: var(--space-4);
	}
	h2 {
		font-size: 1rem;
		color: var(--text-2);
		text-transform: uppercase;
		letter-spacing: 0.08em;
	}
	.wide {
		width: 100%;
	}
	label {
		display: block;
		margin-bottom: var(--space-2);
		color: var(--text-strong);
	}
	fieldset {
		border: 0;
		padding: 0;
		margin: var(--space-4) 0;
	}
	legend {
		color: var(--text-2);
		margin-bottom: var(--space-2);
		padding: 0;
	}
	.choice {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		margin-right: var(--space-5);
		min-height: 44px;
		cursor: pointer;
	}
	.choice input {
		width: 20px;
		height: 20px;
		accent-color: var(--accent);
	}
</style>
