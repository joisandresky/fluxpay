<script lang="ts">
	import { goto, invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import * as Card from '#lib/components/ui/card/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import { apiFetch } from '#lib/api/client.js';
	import { toastError, toastSuccess } from '#lib/feedback.js';

	let email = $state(page.url.searchParams.get('email') ?? '');
	let password = $state('');
	let submitting = $state(false);
	let error = $state<unknown>(null);
	const next = $derived(page.url.searchParams.get('next') || '/dashboard');
	const registered = $derived(page.url.searchParams.get('registered') === '1');

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		error = null;
		submitting = true;
		try {
			await apiFetch('/auth/login', { method: 'POST', body: { email, password } });
			await invalidateAll();
			toastSuccess('Signed in');
			await goto(next);
		} catch (err) {
			error = err;
			toastError(err, 'Login failed');
		} finally {
			submitting = false;
		}
	}
</script>

<Card.Root class="nb-card">
	<Card.Header>
		<Card.Title class="font-display text-2xl">Sign in</Card.Title>
		<Card.Description>Access your merchant sandbox dashboard.</Card.Description>
	</Card.Header>
	<Card.Content>
		{#if registered}
			<div class="mb-4 rounded border-2 border-border bg-success/15 p-3 text-sm" role="status">
				Account created. Sign in with your new credentials.
			</div>
		{/if}
		{#if error}
			<ErrorAlert {error} title="Could not sign in" class="mb-4" />
		{/if}
		<form onsubmit={submit} class="flex flex-col gap-4" novalidate>
			<Field.FieldGroup>
				<Field.Field>
					<Field.FieldLabel for="login-email">Email</Field.FieldLabel>
					<Input id="login-email" type="email" bind:value={email} autocomplete="email" required placeholder="owner@example.test" />
				</Field.Field>
				<Field.Field>
					<Field.FieldLabel for="login-password">Password</Field.FieldLabel>
					<Input id="login-password" type="password" bind:value={password} autocomplete="current-password" required placeholder="Minimum 8 characters" />
				</Field.Field>
			</Field.FieldGroup>
			<Button type="submit" disabled={submitting} class="nb-press shadow-brutal-sm border-2 border-border">
				{#if submitting}<Spinner data-icon="inline-start" />Signing in…{:else}Sign in{/if}
			</Button>
		</form>
		<p class="mt-4 text-sm text-muted-foreground">
			New to FluxPay? <a class="font-semibold underline underline-offset-4" href="/register">Create an account</a>.
		</p>
	</Card.Content>
</Card.Root>
