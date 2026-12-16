<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import * as Alert from '#lib/components/ui/alert/index.js';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import KeyRoundIcon from '@lucide/svelte/icons/key-round';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import InfoIcon from '@lucide/svelte/icons/info';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import SecretDialog from '#lib/components/shared/SecretDialog.svelte';
	import ConfirmDialog from '#lib/components/shared/ConfirmDialog.svelte';
	import CopyButton from '#lib/components/shared/CopyButton.svelte';
	import { ApiError } from '#lib/api/errors.js';
	import { apiFetch } from '#lib/api/client.js';
	import { toastError, toastInfo, toastSuccess } from '#lib/feedback.js';
	import { formatDate } from '#lib/format.js';
	import { API_KEY_SCOPES } from '#lib/constants.js';
	import type { ApiEnvelope, ApiKey, CreatedApiKey } from '#lib/types.js';

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
	const role = $derived(page.data.role);
	let keys = $state<ApiKey[]>([]);
	let loading = $state(true);
	let error = $state<unknown>(null);
	let createOpen = $state(false);
	let selectedScopes = $state<string[]>([]);
	let createError = $state<unknown>(null);
	let scopeError = $state<string | null>(null);
	let creating = $state(false);
	let secretOpen = $state(false);
	let revealedToken = $state('');
	let revokeTarget = $state<ApiKey | null>(null);
	let revokeOpen = $state(false);
	let revoking = $state(false);

	async function load(id: string, signal?: AbortSignal, silent = false) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const response = await apiFetch<ApiEnvelope<ApiKey[]>>('/api-keys', { merchantId: id, signal });
			keys = response.data;
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'API key refresh failed');
			else {
				error = err;
				toastError(err, 'Could not load API keys');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	function toggleScope(scope: string, checked: boolean) {
		selectedScopes = checked ? [...new Set([...selectedScopes, scope])] : selectedScopes.filter((item) => item !== scope);
	}

	function openCreate() {
		selectedScopes = [];
		createError = null;
		scopeError = null;
		createOpen = true;
	}

	async function createKey(event: SubmitEvent) {
		event.preventDefault();
		if (!merchantId || creating) return;
		createError = null;
		scopeError = null;
		if (selectedScopes.length === 0) {
			scopeError = 'Choose at least one scope.';
			return;
		}
		creating = true;
		try {
			const response = await apiFetch<ApiEnvelope<CreatedApiKey>>('/api-keys', {
				merchantId,
				method: 'POST',
				body: { scopes: selectedScopes }
			});
			revealedToken = response.data.token;
			createOpen = false;
			secretOpen = true;
			toastSuccess('API key created', 'Copy the token now; it is shown once.');
			await load(merchantId, undefined, true);
		} catch (err) {
			createError = err;
			toastError(err, 'Could not create API key');
		} finally {
			creating = false;
		}
	}

	async function confirmRevoke() {
		if (!merchantId || !revokeTarget || revoking) return;
		revoking = true;
		try {
			await apiFetch(`/api-keys/${encodeURIComponent(revokeTarget.id)}`, {
				merchantId,
				method: 'DELETE'
			});
			toastSuccess('API key revoked');
			revokeOpen = false;
			revokeTarget = null;
			await load(merchantId, undefined, true);
		} catch (err) {
			toastError(err, 'Could not revoke API key');
		} finally {
			revoking = false;
		}
	}

	function refresh() {
		if (!merchantId) return;
		toastInfo('Refreshing API keys');
		void load(merchantId);
	}

	$effect(() => {
		const id = merchantId;
		if (!browser || !id || role !== 'owner') return;
		const controller = new AbortController();
		void load(id, controller.signal);
		return () => controller.abort();
	});

	$effect(() => {
		if (!secretOpen) revealedToken = '';
	});

	const curlExample = `curl -X POST "$API_BASE/api/v1/payments" \\
  -H "Authorization: Bearer $FLUXPAY_API_KEY" \\
  -H "Idempotency-Key: order-001-create" \\
  -H "Content-Type: application/json" \\
  -d '{"order_ref":"order_001","amount":150000,"currency":"IDR","capture_mode":"AUTOMATIC"}'`;
</script>

<PageHeader title="API Keys" description="Issue and revoke scoped merchant credentials. Tokens are shown once and stored hashed.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={refresh} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
		{#if role === 'owner'}
			<Button class="nb-press border-2 border-border shadow-brutal-sm" onclick={openCreate}>
				<PlusIcon data-icon="inline-start" />Create key
			</Button>
		{/if}
	{/snippet}
</PageHeader>

{#if role !== 'owner'}
	<Alert.Root>
		<InfoIcon />
		<Alert.Title>Owner membership required</Alert.Title>
		<Alert.Description>Only a merchant owner can view or manage API keys. Viewer membership is read-only and this settings page is restricted on the server.</Alert.Description>
	</Alert.Root>
{:else}
	{#if error}
		<ErrorAlert {error} title="Could not load API keys" retry={refresh} />
	{/if}

	<Panel title="Keys" description="Each key is bound to this merchant and carries explicit scopes.">
		{#if loading}
			<div class="flex flex-col gap-2">
				{#each [1, 2, 3] as row (row)}<Skeleton class="h-14" />{/each}
			</div>
		{:else if keys.length === 0}
			<Empty.Root>
				<Empty.Header>
					<Empty.Media variant="icon"><KeyRoundIcon /></Empty.Media>
					<Empty.Title>No API keys yet</Empty.Title>
					<Empty.Description>Create a scoped key for the sample merchant or your integration.</Empty.Description>
				</Empty.Header>
				<Empty.Content>
					<Button class="border-2 border-border shadow-brutal-sm" onclick={openCreate}><PlusIcon data-icon="inline-start" />Create key</Button>
				</Empty.Content>
			</Empty.Root>
		{:else}
			<Table.Root>
				<Table.Header>
					<Table.Row>
						<Table.Head>Prefix</Table.Head>
						<Table.Head>Scopes</Table.Head>
						<Table.Head>Created</Table.Head>
						<Table.Head>Status</Table.Head>
						<Table.Head class="text-right">Action</Table.Head>
					</Table.Row>
				</Table.Header>
				<Table.Body>
					{#each keys as key (key.id)}
						<Table.Row>
							<Table.Cell>
								<div class="font-mono text-xs">{key.prefix}</div>
								<div class="font-mono text-[0.65rem] text-muted-foreground">{key.id}</div>
							</Table.Cell>
							<Table.Cell>
								<div class="flex flex-wrap gap-1">
									{#each key.scopes as scope (scope)}
										<Badge variant="secondary" class="border border-border font-mono text-[0.65rem]">{scope}</Badge>
									{/each}
								</div>
							</Table.Cell>
							<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(key.created_at)}</Table.Cell>
							<Table.Cell>
								{#if key.revoked_at}
									<Badge variant="destructive" class="border border-destructive/40">Revoked {formatDate(key.revoked_at)}</Badge>
								{:else}
									<Badge variant="outline" class="border-border bg-card">Active</Badge>
								{/if}
							</Table.Cell>
							<Table.Cell class="text-right">
								{#if !key.revoked_at}
									<Button variant="outline" size="sm" class="border-2 border-border" onclick={() => { revokeTarget = key; revokeOpen = true; }}>Revoke</Button>
								{:else}
									<span class="text-xs text-muted-foreground">—</span>
								{/if}
							</Table.Cell>
						</Table.Row>
					{/each}
				</Table.Body>
			</Table.Root>
		{/if}
	</Panel>

	<Panel title="API quickstart" description="Replace placeholders with your local base URL, scoped key, and a unique order reference.">
		<div class="flex flex-col gap-2">
			<div class="flex items-center justify-between gap-2">
				<span class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Create a payment intent</span>
				<CopyButton value={curlExample} label="Copy curl example" showLabel />
			</div>
			<pre class="max-w-full overflow-x-auto rounded border-2 border-border bg-muted p-3 font-mono text-xs">{curlExample}</pre>
			<p class="text-xs text-muted-foreground">
				Checkout: open the returned <code class="font-mono">checkout_url</code>. Webhooks: configure an endpoint in <a class="underline underline-offset-4" href="/settings/webhooks">Webhooks</a>; verify <code class="font-mono">FluxPay-Signature</code> over <code class="font-mono">timestamp + "." + raw_body</code>. Full contracts live in the repository API docs.
			</p>
		</div>
	</Panel>
{/if}

<Dialog.Root bind:open={createOpen}>
	<Dialog.Content class="border-2 border-border shadow-brutal-lg sm:max-w-lg">
		<Dialog.Header>
			<Dialog.Title class="font-display text-lg">Create API key</Dialog.Title>
			<Dialog.Description>Select the minimum scopes your integration needs.</Dialog.Description>
		</Dialog.Header>
		<form onsubmit={createKey} class="flex flex-col gap-4" novalidate>
			{#if createError}<ErrorAlert error={createError} title="Could not create key" />{/if}
			<Field.FieldSet>
				<Field.FieldLegend>Scopes</Field.FieldLegend>
				<Field.FieldGroup class="grid gap-2 sm:grid-cols-2">
					{#each API_KEY_SCOPES as scope (scope)}
						<Field.Field orientation="horizontal" data-invalid={scopeError && selectedScopes.length === 0 ? 'true' : undefined}>
							<Checkbox
								id={`scope-${scope}`}
								checked={selectedScopes.includes(scope)}
								onCheckedChange={(checked) => toggleScope(scope, Boolean(checked))}
							/>
							<Field.FieldLabel for={`scope-${scope}`} class="font-mono text-xs">{scope}</Field.FieldLabel>
						</Field.Field>
					{/each}
				</Field.FieldGroup>
				{#if scopeError}<Field.FieldDescription>{scopeError}</Field.FieldDescription>{/if}
			</Field.FieldSet>
			<Dialog.Footer>
				<Button type="button" variant="outline" class="border-2 border-border" onclick={() => (createOpen = false)} disabled={creating}>Cancel</Button>
				<Button type="submit" disabled={creating} class="border-2 border-border shadow-brutal-sm">
					{#if creating}<Spinner data-icon="inline-start" />{/if}
					Create key
				</Button>
			</Dialog.Footer>
		</form>
	</Dialog.Content>
</Dialog.Root>

<SecretDialog bind:open={secretOpen} title="API key created" description="Use this token as Authorization: Bearer <token>." secret={revealedToken} label="API key token" />

<ConfirmDialog
	bind:open={revokeOpen}
	title="Revoke API key?"
	description={`Revoking ${revokeTarget?.prefix ?? 'this key'} takes effect on the next request and cannot be undone.`}
	confirmLabel="Revoke key"
	cancelLabel="Keep key"
	pending={revoking}
	onConfirm={confirmRevoke}
/>
