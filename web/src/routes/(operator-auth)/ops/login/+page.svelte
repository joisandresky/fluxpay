<script lang="ts">
	import { enhance } from '$app/forms';
	import * as Card from '#lib/components/ui/card/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import * as Alert from '#lib/components/ui/alert/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import ShieldIcon from '@lucide/svelte/icons/shield';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
	import type { PageProps } from './$types';

	let { form }: PageProps = $props();
	let submitting = $state(false);
	let token = $state('');
</script>

<main class="flex min-h-svh items-center justify-center bg-background px-4 py-10">
	<div class="flex w-full max-w-md flex-col gap-5">
		<div class="flex items-center justify-between gap-3">
			<h1 class="font-display text-xl font-bold tracking-tight"><a href="/login">FluxPay</a></h1>
			<span class="rounded-full border-2 border-border bg-accent px-3 py-1 text-xs font-bold text-accent-foreground shadow-brutal-sm">Operator console</span>
		</div>
		<Card.Root class="nb-card">
			<Card.Header>
				<Card.Title class="flex items-center gap-2 font-display text-2xl"><ShieldIcon class="size-5" />Operator sign in</Card.Title>
				<Card.Description>Enter the operator token configured on the API. It is validated on the server and stored only in an encrypted HttpOnly cookie.</Card.Description>
			</Card.Header>
			<Card.Content>
				{#if form?.error}
					<Alert.Root variant="destructive" class="mb-4">
						<TriangleAlertIcon />
						<Alert.Title>Could not sign in</Alert.Title>
						<Alert.Description>{form.error}</Alert.Description>
					</Alert.Root>
				{/if}
				<form
					method="POST"
					action="/ops/login?/login"
					class="flex flex-col gap-4"
					use:enhance={() => {
						submitting = true;
						return async ({ update }) => {
							await update();
							submitting = false;
						};
					}}
				>
					<Field.Field>
						<Field.FieldLabel for="operator-token">Operator token</Field.FieldLabel>
						<Input id="operator-token" name="token" type="password" bind:value={token} autocomplete="off" required placeholder="Paste OPERATOR_TOKEN" />
						<Field.FieldDescription>Never stored in browser storage or bundled into client JavaScript by FluxPay.</Field.FieldDescription>
					</Field.Field>
					<Button type="submit" disabled={submitting} class="nb-press border-2 border-border shadow-brutal-sm">
						{#if submitting}<Spinner data-icon="inline-start" />Verifying…{:else}Continue to operators{/if}
					</Button>
				</form>
			</Card.Content>
		</Card.Root>
		<p class="text-center text-xs text-muted-foreground">Merchant dashboard? <a class="underline underline-offset-4" href="/login">Sign in as merchant</a>.</p>
	</div>
</main>
