<script lang="ts">
	import { goto, invalidateAll } from '$app/navigation';
	import * as Card from '#lib/components/ui/card/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import { apiFetch } from '#lib/api/client.js';
	import { toastError, toastSuccess } from '#lib/feedback.js';

	let name = $state('');
	let email = $state('');
	let address = $state('');
	let phoneNumber = $state('');
	let website = $state('');
	let submitting = $state(false);
	let error = $state<unknown>(null);
	let fieldErrors = $state<{ name?: string; email?: string; phone_number?: string }>({});

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		error = null;
		fieldErrors = {};
		if (!name.trim()) fieldErrors.name = 'Merchant name is required.';
		if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim())) fieldErrors.email = 'Enter a valid business email.';
		if (phoneNumber.length > 50) fieldErrors.phone_number = 'Phone number must be 50 characters or fewer.';
		if (Object.keys(fieldErrors).length > 0) return;
		submitting = true;
		try {
			await apiFetch('/merchants', {
				method: 'POST',
				body: {
					name: name.trim(),
					email: email.trim(),
					address: address.trim() || null,
					phone_number: phoneNumber.trim() || null,
					website: website.trim() || null
				}
			});
			await invalidateAll();
			toastSuccess('Merchant created', 'You are now the owner of this merchant.');
			await goto('/dashboard');
		} catch (err) {
			error = err;
			toastError(err, 'Could not create merchant');
		} finally {
			submitting = false;
		}
	}
</script>

<div class="mx-auto flex w-full max-w-2xl flex-col gap-5">
	<header class="border-b-2 border-border pb-4">
		<h1 class="font-display text-2xl font-bold sm:text-3xl">Create your first merchant</h1>
		<p class="mt-1 text-sm text-muted-foreground">Your account needs a merchant membership before you can use the dashboard. This creates the merchant and makes you its owner.</p>
	</header>
	<Card.Root class="nb-card">
		<Card.Content>
			{#if error}<ErrorAlert {error} title="Could not create merchant" class="mb-4" />{/if}
			<form onsubmit={submit} class="flex flex-col gap-4" novalidate>
				<Field.FieldGroup>
					<Field.Field data-invalid={fieldErrors.name ? 'true' : undefined}>
						<Field.FieldLabel for="merchant-name">Merchant name</Field.FieldLabel>
						<Input id="merchant-name" bind:value={name} aria-invalid={fieldErrors.name ? 'true' : undefined} required placeholder="Demo Shop" />
						{#if fieldErrors.name}<Field.FieldDescription>{fieldErrors.name}</Field.FieldDescription>{/if}
					</Field.Field>
					<Field.Field data-invalid={fieldErrors.email ? 'true' : undefined}>
						<Field.FieldLabel for="merchant-email">Business email</Field.FieldLabel>
						<Input id="merchant-email" type="email" bind:value={email} aria-invalid={fieldErrors.email ? 'true' : undefined} required placeholder="shop@example.test" />
						{#if fieldErrors.email}<Field.FieldDescription>{fieldErrors.email}</Field.FieldDescription>{/if}
					</Field.Field>
					<Field.Field>
						<Field.FieldLabel for="merchant-address">Address <span class="text-muted-foreground">(optional)</span></Field.FieldLabel>
						<Input id="merchant-address" bind:value={address} placeholder="Jakarta" />
					</Field.Field>
					<Field.Field data-invalid={fieldErrors.phone_number ? 'true' : undefined}>
						<Field.FieldLabel for="merchant-phone">Phone number <span class="text-muted-foreground">(optional)</span></Field.FieldLabel>
						<Input id="merchant-phone" bind:value={phoneNumber} aria-invalid={fieldErrors.phone_number ? 'true' : undefined} placeholder="+62 21 0000 0000" />
						{#if fieldErrors.phone_number}<Field.FieldDescription>{fieldErrors.phone_number}</Field.FieldDescription>{/if}
					</Field.Field>
					<Field.Field>
						<Field.FieldLabel for="merchant-website">Website <span class="text-muted-foreground">(optional)</span></Field.FieldLabel>
						<Input id="merchant-website" bind:value={website} placeholder="https://shop.example.test" />
					</Field.Field>
				</Field.FieldGroup>
				<Button type="submit" disabled={submitting} class="nb-press border-2 border-border shadow-brutal-sm">
					{#if submitting}<Spinner data-icon="inline-start" />Creating merchant…{:else}Create merchant{/if}
				</Button>
			</form>
		</Card.Content>
	</Card.Root>
</div>
