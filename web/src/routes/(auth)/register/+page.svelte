<script lang="ts">
	import { goto } from '$app/navigation';
	import * as Card from '#lib/components/ui/card/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import { apiFetch } from '#lib/api/client.js';
	import { toastError, toastSuccess } from '#lib/feedback.js';

	let email = $state('');
	let password = $state('');
	let submitting = $state(false);
	let error = $state<unknown>(null);
	let fieldErrors = $state<{ email?: string; password?: string }>({});

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		error = null;
		fieldErrors = {};
		if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim())) fieldErrors.email = 'Enter a valid email address.';
		if (password.length < 8) fieldErrors.password = 'Password must be at least 8 characters.';
		if (Object.keys(fieldErrors).length > 0) return;
		submitting = true;
		try {
			await apiFetch('/auth/register', { method: 'POST', body: { email: email.trim(), password } });
			toastSuccess('Account created', 'Sign in with your new credentials.');
			await goto(`/login?email=${encodeURIComponent(email.trim())}&registered=1`);
		} catch (err) {
			error = err;
			toastError(err, 'Registration failed');
		} finally {
			submitting = false;
		}
	}
</script>

<Card.Root class="nb-card">
	<Card.Header>
		<Card.Title class="font-display text-2xl">Create account</Card.Title>
		<Card.Description>Accounts are separate from merchants. You will create your first merchant after signing in.</Card.Description>
	</Card.Header>
	<Card.Content>
		{#if error}
			<ErrorAlert {error} title="Could not register" class="mb-4" />
		{/if}
		<form onsubmit={submit} class="flex flex-col gap-4" novalidate>
			<Field.FieldGroup>
				<Field.Field data-invalid={fieldErrors.email ? 'true' : undefined}>
					<Field.FieldLabel for="register-email">Email</Field.FieldLabel>
					<Input id="register-email" type="email" bind:value={email} aria-invalid={fieldErrors.email ? 'true' : undefined} autocomplete="email" placeholder="owner@example.test" />
					{#if fieldErrors.email}<Field.FieldDescription>{fieldErrors.email}</Field.FieldDescription>{/if}
				</Field.Field>
				<Field.Field data-invalid={fieldErrors.password ? 'true' : undefined}>
					<Field.FieldLabel for="register-password">Password</Field.FieldLabel>
					<Input id="register-password" type="password" bind:value={password} aria-invalid={fieldErrors.password ? 'true' : undefined} autocomplete="new-password" placeholder="At least 8 characters" />
					{#if fieldErrors.password}
						<Field.FieldDescription>{fieldErrors.password}</Field.FieldDescription>
					{:else}
						<Field.FieldDescription>Use at least 8 characters. Passwords are hashed and never shown again.</Field.FieldDescription>
					{/if}
				</Field.Field>
			</Field.FieldGroup>
			<Button type="submit" disabled={submitting} class="nb-press shadow-brutal-sm border-2 border-border">
				{#if submitting}<Spinner data-icon="inline-start" />Creating account…{:else}Create account{/if}
			</Button>
		</form>
		<p class="mt-4 text-sm text-muted-foreground">
			Already registered? <a class="font-semibold underline underline-offset-4" href="/login">Sign in</a>.
		</p>
	</Card.Content>
</Card.Root>
