<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import * as Tabs from '#lib/components/ui/tabs/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import * as Alert from '#lib/components/ui/alert/index.js';
	import * as Select from '#lib/components/ui/select/index.js';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import WebhookIcon from '@lucide/svelte/icons/webhook';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import RotateCwIcon from '@lucide/svelte/icons/rotate-cw';
	import SendIcon from '@lucide/svelte/icons/send';
	import InfoIcon from '@lucide/svelte/icons/info';
	import ArrowUpRightIcon from '@lucide/svelte/icons/arrow-up-right';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import StatusBadge from '#lib/components/shared/StatusBadge.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import SecretDialog from '#lib/components/shared/SecretDialog.svelte';
	import ConfirmDialog from '#lib/components/shared/ConfirmDialog.svelte';
	import CopyButton from '#lib/components/shared/CopyButton.svelte';
	import { ApiError } from '#lib/api/errors.js';
	import { apiFetch } from '#lib/api/client.js';
	import { toastError, toastInfo, toastSuccess, toastPending } from '#lib/feedback.js';
	import { formatDate } from '#lib/format.js';
	import { WEBHOOK_EVENT_TYPES } from '#lib/constants.js';
	import type {
		ApiEnvelope,
		ListResponse,
		WebhookAttempt,
		WebhookDelivery,
		WebhookEndpoint,
		WebhookEndpointSecret
	} from '#lib/types.js';

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
	const role = $derived(page.data.role);

	let endpoints = $state<WebhookEndpoint[]>([]);
	let deliveries = $state<WebhookDelivery[]>([]);
	let loading = $state(true);
	let deliveriesLoading = $state(true);
	let error = $state<unknown>(null);
	let deliveriesError = $state<unknown>(null);
	let tab = $state('endpoints');

	// Endpoint form dialog
	let formOpen = $state(false);
	let formMode = $state<'create' | 'edit'>('create');
	let editing = $state<WebhookEndpoint | null>(null);
	let url = $state('');
	let eventTypes = $state<string[]>([]);
	let enabled = $state(true);
	let formError = $state<unknown>(null);
	let urlError = $state<string | null>(null);
	let typesError = $state<string | null>(null);
	let saving = $state(false);

	// Secret reveal
	let secretOpen = $state(false);
	let secretValue = $state('');
	let secretTitle = $state('Webhook secret');

	// Confirmations
	let deleteTarget = $state<WebhookEndpoint | null>(null);
	let deleteOpen = $state(false);
	let deleting = $state(false);
	let rotateTarget = $state<WebhookEndpoint | null>(null);
	let rotateOpen = $state(false);
	let rotating = $state(false);
	let replayTarget = $state<WebhookDelivery | null>(null);
	let replayOpen = $state(false);
	let replaying = $state(false);
	let testingEndpointId = $state<string | null>(null);

	// Delivery filters + detail
	let deliveryEndpointFilter = $state('');
	let deliveryTypeFilter = $state('');
	let appliedDeliveryFilter = $state({ endpoint_id: '', event_type: '' });
	let selectedDelivery = $state<WebhookDelivery | null>(null);
	let selectedAttempts = $state<WebhookAttempt[]>([]);
	let deliveryOpen = $state(false);
	let deliveryDetailLoading = $state(false);
	let deliveryDetailError = $state<unknown>(null);

	async function loadEndpoints(id: string, signal?: AbortSignal, silent = false) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const response = await apiFetch<ListResponse<WebhookEndpoint>>('/webhook-endpoints', { merchantId: id, signal });
			endpoints = response.data;
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'Webhook endpoint refresh failed');
			else {
				error = err;
				toastError(err, 'Could not load webhook endpoints');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	async function loadDeliveries(id: string, filters: { endpoint_id: string; event_type: string }, signal?: AbortSignal, silent = false) {
		if (!silent) {
			deliveriesLoading = true;
			deliveriesError = null;
		}
		try {
			const params = new URLSearchParams();
			if (filters.endpoint_id) params.set('endpoint_id', filters.endpoint_id);
			if (filters.event_type) params.set('event_type', filters.event_type);
			const query = params.toString();
			const response = await apiFetch<ListResponse<WebhookDelivery>>(
				`/webhook-deliveries${query ? `?${query}` : ''}`,
				{ merchantId: id, signal }
			);
			deliveries = response.data;
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'Delivery refresh failed');
			else {
				deliveriesError = err;
				toastError(err, 'Could not load deliveries');
			}
		} finally {
			if (!signal?.aborted && !silent) deliveriesLoading = false;
		}
	}

	async function reloadAll(silent = true) {
		if (!merchantId) return;
		await Promise.all([
			loadEndpoints(merchantId, undefined, silent),
			loadDeliveries(merchantId, appliedDeliveryFilter, undefined, silent)
		]);
	}

	function openCreate() {
		formMode = 'create';
		editing = null;
		url = '';
		eventTypes = ['payment.succeeded'];
		enabled = true;
		formError = null;
		urlError = null;
		typesError = null;
		formOpen = true;
	}

	function openEdit(endpoint: WebhookEndpoint) {
		formMode = 'edit';
		editing = endpoint;
		url = endpoint.url;
		eventTypes = [...endpoint.event_types];
		enabled = endpoint.enabled;
		formError = null;
		urlError = null;
		typesError = null;
		formOpen = true;
	}

	function toggleEventType(type: string, checked: boolean) {
		eventTypes = checked ? [...new Set([...eventTypes, type])] : eventTypes.filter((item) => item !== type);
	}

	async function saveEndpoint(event: SubmitEvent) {
		event.preventDefault();
		if (!merchantId || saving) return;
		formError = null;
		urlError = null;
		typesError = null;
		let invalid = false;
		try {
			const parsed = new URL(url.trim());
			if (!['http:', 'https:'].includes(parsed.protocol)) {
				urlError = 'Use an http or https URL.';
				invalid = true;
			}
		} catch {
			urlError = 'Enter a valid absolute URL.';
			invalid = true;
		}
		if (eventTypes.length === 0) {
			typesError = 'Choose at least one event type.';
			invalid = true;
		}
		if (invalid) return;
		saving = true;
		try {
			if (formMode === 'create') {
				const response = await apiFetch<ApiEnvelope<WebhookEndpointSecret>>('/webhook-endpoints', {
					merchantId,
					method: 'POST',
					body: { url: url.trim(), event_types: eventTypes }
				});
				secretValue = response.data.secret;
				secretTitle = 'Webhook signing secret';
				secretOpen = true;
				formOpen = false;
				toastSuccess('Webhook endpoint created', 'Copy the signing secret now; it is shown once.');
			} else if (editing) {
				await apiFetch<ApiEnvelope<WebhookEndpoint>>(`/webhook-endpoints/${encodeURIComponent(editing.id)}`, {
					merchantId,
					method: 'PATCH',
					body: { url: url.trim(), event_types: eventTypes, enabled }
				});
				formOpen = false;
				toastSuccess('Webhook endpoint updated');
			}
			await loadEndpoints(merchantId, undefined, true);
		} catch (err) {
			const apiError = err instanceof ApiError ? err : null;
			if (apiError?.code === 'WEBHOOK_URL_NOT_ALLOWED') {
				urlError = 'This URL origin is not in WEBHOOK_ALLOWED_ORIGINS. Ask the operator to allow the exact origin.';
			} else if (apiError?.code === 'VALIDATION_ERROR' || apiError?.status === 400) {
				typesError = apiError.message;
			} else {
				formError = err;
				toastError(err, formMode === 'create' ? 'Could not create endpoint' : 'Could not update endpoint');
			}
		} finally {
			saving = false;
		}
	}

	async function confirmDelete() {
		if (!merchantId || !deleteTarget || deleting) return;
		deleting = true;
		try {
			await apiFetch(`/webhook-endpoints/${encodeURIComponent(deleteTarget.id)}`, {
				merchantId,
				method: 'DELETE'
			});
			toastSuccess('Webhook endpoint disabled');
			deleteOpen = false;
			deleteTarget = null;
			await loadEndpoints(merchantId, undefined, true);
		} catch (err) {
			toastError(err, 'Could not disable endpoint');
		} finally {
			deleting = false;
		}
	}

	async function confirmRotate() {
		if (!merchantId || !rotateTarget || rotating) return;
		rotating = true;
		try {
			const response = await apiFetch<ApiEnvelope<WebhookEndpointSecret>>(
				`/webhook-endpoints/${encodeURIComponent(rotateTarget.id)}/rotate-secret`,
				{ merchantId, method: 'POST' }
			);
			secretValue = response.data.secret;
			secretTitle = 'New webhook signing secret';
			secretOpen = true;
			rotateOpen = false;
			rotateTarget = null;
			toastSuccess('Webhook secret rotated', 'New deliveries use the new secret from now on.');
			await loadEndpoints(merchantId, undefined, true);
		} catch (err) {
			toastError(err, 'Could not rotate secret');
		} finally {
			rotating = false;
		}
	}

	async function openDelivery(delivery: WebhookDelivery) {
		selectedDelivery = delivery;
		selectedAttempts = [];
		deliveryOpen = true;
		deliveryDetailError = null;
		if (!merchantId) return;
		deliveryDetailLoading = true;
		try {
			const response = await apiFetch<ApiEnvelope<{ delivery: WebhookDelivery; attempts: WebhookAttempt[] }>>(
				`/webhook-deliveries/${encodeURIComponent(delivery.id)}`,
				{ merchantId }
			);
			selectedDelivery = response.data.delivery;
			selectedAttempts = response.data.attempts;
		} catch (err) {
			deliveryDetailError = err;
			toastError(err, 'Could not load delivery detail');
		} finally {
			deliveryDetailLoading = false;
		}
	}

	async function confirmReplay() {
		if (!merchantId || !replayTarget || replaying) return;
		replaying = true;
		try {
			const response = await apiFetch<ApiEnvelope<WebhookDelivery>>(
				`/webhook-deliveries/${encodeURIComponent(replayTarget.id)}/replay`,
				{ merchantId, method: 'POST' }
			);
			toastPending('Webhook replay queued', `Delivery ${response.data.id} keeps the same logical event ID.`);
			replayOpen = false;
			if (selectedDelivery?.id === replayTarget.id) selectedDelivery = response.data;
			replayTarget = null;
			await reloadAll(true);
		} catch (err) {
			toastError(err, 'Could not replay delivery');
		} finally {
			replaying = false;
		}
	}

	async function sendTestEvent(endpoint: WebhookEndpoint) {
		if (!merchantId || testingEndpointId) return;
		testingEndpointId = endpoint.id;
		try {
			const response = await apiFetch<ApiEnvelope<WebhookDelivery>>(
				`/webhook-endpoints/${encodeURIComponent(endpoint.id)}/test`,
				{ merchantId, method: 'POST' }
			);
			toastPending('Test event queued', `Delivery ${response.data.id} sends event type webhook.test with the current signing secret.`);
			tab = 'deliveries';
			await reloadAll(true);
		} catch (err) {
			toastError(err, 'Could not send test event');
		} finally {
			testingEndpointId = null;
		}
	}

	function applyDeliveryFilter(event: SubmitEvent) {
		event.preventDefault();
		appliedDeliveryFilter = { endpoint_id: deliveryEndpointFilter, event_type: deliveryTypeFilter };
	}

	function clearDeliveryFilter() {
		deliveryEndpointFilter = '';
		deliveryTypeFilter = '';
		appliedDeliveryFilter = { endpoint_id: '', event_type: '' };
	}

	function refresh() {
		if (!merchantId) return;
		toastInfo('Refreshing webhook data');
		void reloadAll(false);
	}

	$effect(() => {
		const id = merchantId;
		if (!browser || !id || role !== 'owner') return;
		const controller = new AbortController();
		void loadEndpoints(id, controller.signal);
		return () => controller.abort();
	});

	const deliveryFilterKey = $derived(JSON.stringify(appliedDeliveryFilter));
	$effect(() => {
		const id = merchantId;
		const filters = appliedDeliveryFilter;
		const activeTab = tab;
		void deliveryFilterKey;
		if (!browser || !id || role !== 'owner' || activeTab !== 'deliveries') return;
		const controller = new AbortController();
		void loadDeliveries(id, filters, controller.signal);
		return () => controller.abort();
	});

	$effect(() => {
		if (!secretOpen) secretValue = '';
	});
</script>

<PageHeader title="Webhooks" description="Configure allowlisted merchant endpoints, rotate signing secrets, inspect delivery attempts and replay failed events.">
	{#snippet actions()}
		{#if role === 'owner'}
			<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={refresh} disabled={loading}>
				<RefreshCwIcon data-icon="inline-start" />Refresh
			</Button>
			<Button class="nb-press border-2 border-border shadow-brutal-sm" onclick={openCreate}>
				<PlusIcon data-icon="inline-start" />Add endpoint
			</Button>
		{/if}
	{/snippet}
</PageHeader>

{#if role !== 'owner'}
	<Alert.Root>
		<InfoIcon />
		<Alert.Title>Owner membership required</Alert.Title>
		<Alert.Description>Webhook endpoints, signing secrets and delivery history are owner-only settings. Viewer membership is read-only.</Alert.Description>
	</Alert.Root>
{:else}
	<Tabs.Root bind:value={tab}>
		<Tabs.List class="w-fit rounded border-2 border-border bg-card p-1 shadow-brutal-sm">
			<Tabs.Trigger value="endpoints">Endpoints</Tabs.Trigger>
			<Tabs.Trigger value="deliveries">Deliveries</Tabs.Trigger>
		</Tabs.List>
		<Tabs.Content value="endpoints" class="mt-4 flex flex-col gap-4">
			{#if error}
				<ErrorAlert {error} title="Could not load webhook endpoints" retry={refresh} />
			{/if}
			<Panel title="Endpoints" description="Allowed origins come from WEBHOOK_ALLOWED_ORIGINS. Redirects are not followed.">
				{#if loading}
					<div class="flex flex-col gap-2">
						{#each [1, 2, 3] as row (row)}<Skeleton class="h-14" />{/each}
					</div>
				{:else if endpoints.length === 0}
					<Empty.Root>
						<Empty.Header>
							<Empty.Media variant="icon"><WebhookIcon /></Empty.Media>
							<Empty.Title>No webhook endpoints</Empty.Title>
							<Empty.Description>Add an allowlisted receiver URL and choose at least one event type.</Empty.Description>
						</Empty.Header>
						<Empty.Content>
							<Button class="border-2 border-border shadow-brutal-sm" onclick={openCreate}><PlusIcon data-icon="inline-start" />Add endpoint</Button>
						</Empty.Content>
					</Empty.Root>
				{:else}
					<Table.Root>
						<Table.Header>
							<Table.Row>
								<Table.Head>Endpoint</Table.Head>
								<Table.Head>Event types</Table.Head>
								<Table.Head>Enabled</Table.Head>
								<Table.Head>Created</Table.Head>
								<Table.Head class="text-right">Actions</Table.Head>
							</Table.Row>
						</Table.Header>
						<Table.Body>
							{#each endpoints as endpoint (endpoint.id)}
								<Table.Row>
									<Table.Cell>
										<div class="break-all font-mono text-xs">{endpoint.url}</div>
										<div class="font-mono text-[0.65rem] text-muted-foreground">{endpoint.id}</div>
									</Table.Cell>
									<Table.Cell>
										<div class="flex max-w-sm flex-wrap gap-1">
											{#each endpoint.event_types as type (type)}
												<Badge variant="secondary" class="border border-border font-mono text-[0.65rem]">{type}</Badge>
											{/each}
										</div>
									</Table.Cell>
									<Table.Cell>
										{#if endpoint.enabled}
											<Badge variant="outline" class="border-border bg-card">Enabled</Badge>
										{:else}
											<Badge variant="destructive" class="border border-destructive/40">Disabled</Badge>
										{/if}
									</Table.Cell>
									<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(endpoint.created_at)}</Table.Cell>
									<Table.Cell>
										<div class="flex flex-wrap justify-end gap-1">
											<Button variant="outline" size="sm" class="border-2 border-border" disabled={!endpoint.enabled || testingEndpointId === endpoint.id} onclick={() => sendTestEvent(endpoint)}>
												{#if testingEndpointId === endpoint.id}<Spinner data-icon="inline-start" />{:else}<SendIcon data-icon="inline-start" />{/if}
												Send test
											</Button>
											<Button variant="outline" size="sm" class="border-2 border-border" onclick={() => openEdit(endpoint)}>Edit</Button>
											<Button variant="outline" size="sm" class="border-2 border-border" onclick={() => { rotateTarget = endpoint; rotateOpen = true; }}>Rotate secret</Button>
											<Button variant="destructive" size="sm" class="border-2 border-destructive" onclick={() => { deleteTarget = endpoint; deleteOpen = true; }}>Disable</Button>
										</div>
									</Table.Cell>
								</Table.Row>
							{/each}
						</Table.Body>
					</Table.Root>
				{/if}
			</Panel>
		</Tabs.Content>

		<Tabs.Content value="deliveries" class="mt-4 flex flex-col gap-4">
			<Panel title="Filter deliveries" description="Inspect delivery attempts and replay failed events with the stable logical event ID.">
				<form onsubmit={applyDeliveryFilter} class="flex flex-wrap items-end gap-3">
					<Field.Field class="min-w-[14rem]">
						<Field.FieldLabel for="delivery-endpoint-filter">Endpoint</Field.FieldLabel>
						<Select.Root type="single" value={deliveryEndpointFilter} onValueChange={(value) => (deliveryEndpointFilter = value)}>
							<Select.Trigger id="delivery-endpoint-filter" class="h-9 w-full border-2 border-border bg-background shadow-brutal-sm">
								<Select.Value placeholder="Any endpoint" />
							</Select.Trigger>
							<Select.Content>
								<Select.Group>
									<Select.Item value="" label="Any endpoint">Any endpoint</Select.Item>
									{#each endpoints as endpoint (endpoint.id)}
										<Select.Item value={endpoint.id} label={endpoint.url}>{endpoint.url}</Select.Item>
									{/each}
								</Select.Group>
							</Select.Content>
						</Select.Root>
					</Field.Field>
					<Field.Field class="min-w-[14rem]">
						<Field.FieldLabel for="delivery-type-filter">Event type</Field.FieldLabel>
						<Select.Root type="single" value={deliveryTypeFilter} onValueChange={(value) => (deliveryTypeFilter = value)}>
							<Select.Trigger id="delivery-type-filter" class="h-9 w-full border-2 border-border bg-background shadow-brutal-sm">
								<Select.Value placeholder="Any event" />
							</Select.Trigger>
							<Select.Content>
								<Select.Group>
									<Select.Item value="" label="Any event">Any event</Select.Item>
									{#each WEBHOOK_EVENT_TYPES as type (type)}
										<Select.Item value={type} label={type}>{type}</Select.Item>
									{/each}
								</Select.Group>
							</Select.Content>
						</Select.Root>
					</Field.Field>
					<Button type="submit" class="border-2 border-border shadow-brutal-sm">Filter</Button>
					<Button type="button" variant="outline" onclick={clearDeliveryFilter} class="border-2 border-border shadow-brutal-sm">Clear</Button>
				</form>
			</Panel>

			{#if deliveriesError}
				<ErrorAlert error={deliveriesError} title="Could not load webhook deliveries" retry={() => merchantId && loadDeliveries(merchantId, appliedDeliveryFilter)} />
			{/if}

			<Panel title="Deliveries" description="Retries are recorded as append-only attempts. 408/429/5xx/network errors retry up to 5 attempts, then dead-letter.">
				{#if deliveriesLoading}
					<div class="flex flex-col gap-2">
						{#each [1, 2, 3, 4] as row (row)}<Skeleton class="h-11" />{/each}
					</div>
				{:else if deliveries.length === 0}
					<Empty.Root>
						<Empty.Header>
							<Empty.Media variant="icon"><SendIcon /></Empty.Media>
							<Empty.Title>No webhook deliveries</Empty.Title>
							<Empty.Description>Deliveries appear after a domain event is fanned out to an enabled endpoint.</Empty.Description>
						</Empty.Header>
					</Empty.Root>
				{:else}
					<Table.Root>
						<Table.Header>
							<Table.Row>
								<Table.Head>Delivery</Table.Head>
								<Table.Head>Event</Table.Head>
								<Table.Head>Status</Table.Head>
								<Table.Head class="text-right">Attempts</Table.Head>
								<Table.Head>Last result</Table.Head>
								<Table.Head>Created</Table.Head>
								<Table.Head class="text-right">Actions</Table.Head>
							</Table.Row>
						</Table.Header>
						<Table.Body>
							{#each deliveries as delivery (delivery.id)}
								<Table.Row class="hover:bg-muted/60">
									<Table.Cell>
										<div class="font-mono text-xs">{delivery.id}</div>
										<div class="font-mono text-[0.65rem] text-muted-foreground">event {delivery.event_id}</div>
									</Table.Cell>
									<Table.Cell class="font-mono text-xs">{delivery.event_type}</Table.Cell>
									<Table.Cell><StatusBadge status={delivery.status} /></Table.Cell>
									<Table.Cell class="text-right font-mono text-xs">{delivery.attempts}</Table.Cell>
									<Table.Cell class="text-xs text-muted-foreground">
										{delivery.last_status_code ? `HTTP ${delivery.last_status_code}` : delivery.last_error ? 'Network error' : '—'}
									</Table.Cell>
									<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(delivery.created_at)}</Table.Cell>
									<Table.Cell>
										<div class="flex justify-end gap-1">
											<Button variant="ghost" size="icon-sm" onclick={() => openDelivery(delivery)} aria-label={`Open delivery ${delivery.id}`}><ArrowUpRightIcon /></Button>
											<Button variant="outline" size="sm" class="border-2 border-border" onclick={() => { replayTarget = delivery; replayOpen = true; }}>Replay</Button>
										</div>
									</Table.Cell>
								</Table.Row>
							{/each}
						</Table.Body>
					</Table.Root>
				{/if}
			</Panel>
		</Tabs.Content>
	</Tabs.Root>
{/if}

<Dialog.Root bind:open={formOpen}>
	<Dialog.Content class="border-2 border-border shadow-brutal-lg sm:max-w-xl">
		<Dialog.Header>
			<Dialog.Title class="font-display text-lg">{formMode === 'create' ? 'Add webhook endpoint' : 'Edit webhook endpoint'}</Dialog.Title>
			<Dialog.Description>Only origins in WEBHOOK_ALLOWED_ORIGINS are accepted. Redirects are never followed.</Dialog.Description>
		</Dialog.Header>
		<form onsubmit={saveEndpoint} class="flex max-h-[70vh] flex-col gap-4 overflow-y-auto pr-1" novalidate>
			{#if formError}<ErrorAlert error={formError} title="Could not save endpoint" />{/if}
			<Field.Field data-invalid={urlError ? 'true' : undefined}>
				<Field.FieldLabel for="webhook-url">Endpoint URL</Field.FieldLabel>
				<Input id="webhook-url" bind:value={url} aria-invalid={urlError ? 'true' : undefined} placeholder="http://127.0.0.1:9090/webhook" />
				{#if urlError}<Field.FieldDescription>{urlError}</Field.FieldDescription>{/if}
			</Field.Field>
			<Field.FieldSet>
				<Field.FieldLegend>Event types</Field.FieldLegend>
				<Field.FieldGroup class="grid gap-2 sm:grid-cols-2">
					{#each WEBHOOK_EVENT_TYPES as type (type)}
						<Field.Field orientation="horizontal">
							<Checkbox id={`webhook-type-${type}`} checked={eventTypes.includes(type)} onCheckedChange={(checked) => toggleEventType(type, Boolean(checked))} />
							<Field.FieldLabel for={`webhook-type-${type}`} class="font-mono text-xs">{type}</Field.FieldLabel>
						</Field.Field>
					{/each}
				</Field.FieldGroup>
				{#if typesError}<Field.FieldDescription>{typesError}</Field.FieldDescription>{/if}
			</Field.FieldSet>
			{#if formMode === 'edit'}
				<Field.Field orientation="horizontal">
					<Checkbox id="webhook-enabled" bind:checked={enabled} />
					<Field.FieldLabel for="webhook-enabled">Enabled</Field.FieldLabel>
				</Field.Field>
			{/if}
			<Dialog.Footer>
				<Button type="button" variant="outline" class="border-2 border-border" onclick={() => (formOpen = false)} disabled={saving}>Cancel</Button>
				<Button type="submit" disabled={saving} class="border-2 border-border shadow-brutal-sm">
					{#if saving}<Spinner data-icon="inline-start" />{/if}
					{formMode === 'create' ? 'Create endpoint' : 'Save changes'}
				</Button>
			</Dialog.Footer>
		</form>
	</Dialog.Content>
</Dialog.Root>

<Sheet.Root bind:open={deliveryOpen}>
	<Sheet.Content side="right" class="w-full overflow-y-auto border-l-2 border-border sm:max-w-2xl">
		<Sheet.Header>
			<Sheet.Title class="font-display text-lg">Webhook delivery</Sheet.Title>
			<Sheet.Description>Attempt history is append-only; response details are redacted to status and bounded error text.</Sheet.Description>
		</Sheet.Header>
		<div class="flex flex-col gap-4 px-4 pb-6">
			{#if deliveryDetailError}
				<ErrorAlert error={deliveryDetailError} title="Could not load delivery detail" retry={() => selectedDelivery && openDelivery(selectedDelivery)} />
			{:else if deliveryDetailLoading && !selectedDelivery}
				<Skeleton class="h-40" />
			{:else if selectedDelivery}
				<div class="flex flex-wrap items-center justify-between gap-2">
					<span class="font-mono text-sm">{selectedDelivery.event_id}</span>
					<StatusBadge status={selectedDelivery.status} />
				</div>
				<dl class="grid grid-cols-[8rem_1fr] gap-x-3 gap-y-2 text-sm">
					<dt class="text-muted-foreground">Delivery ID</dt>
					<dd class="flex items-center gap-1 break-all font-mono text-xs">{selectedDelivery.id}<CopyButton value={selectedDelivery.id} label="Copy delivery ID" /></dd>
					<dt class="text-muted-foreground">Endpoint</dt>
					<dd class="break-all font-mono text-xs">{selectedDelivery.endpoint_id}</dd>
					<dt class="text-muted-foreground">Event type</dt>
					<dd class="font-mono text-xs">{selectedDelivery.event_type}</dd>
					<dt class="text-muted-foreground">Attempts</dt>
					<dd class="font-mono text-xs">{selectedDelivery.attempts}</dd>
					<dt class="text-muted-foreground">Last status</dt>
					<dd class="font-mono text-xs">{selectedDelivery.last_status_code ?? '—'}</dd>
					<dt class="text-muted-foreground">Last error</dt>
					<dd class="break-all text-xs text-muted-foreground">{selectedDelivery.last_error || '—'}</dd>
					<dt class="text-muted-foreground">Created</dt>
					<dd class="font-mono text-xs">{formatDate(selectedDelivery.created_at)}</dd>
					<dt class="text-muted-foreground">Delivered</dt>
					<dd class="font-mono text-xs">{formatDate(selectedDelivery.delivered_at)}</dd>
				</dl>
				{#if role === 'owner'}
					<Button variant="outline" class="w-fit border-2 border-border shadow-brutal-sm" onclick={() => { replayTarget = selectedDelivery; replayOpen = true; }}>
						<RotateCwIcon data-icon="inline-start" />Replay delivery
					</Button>
				{/if}
				<div>
					<h3 class="mb-2 font-display text-sm font-bold">Attempt history</h3>
					{#if selectedAttempts.length === 0}
						<p class="text-sm text-muted-foreground">No attempt rows recorded.</p>
					{:else}
						<Table.Root>
							<Table.Header>
								<Table.Row>
									<Table.Head>#</Table.Head>
									<Table.Head>Outcome</Table.Head>
									<Table.Head>Status</Table.Head>
									<Table.Head>Error</Table.Head>
									<Table.Head class="text-right">ms</Table.Head>
									<Table.Head>Time</Table.Head>
								</Table.Row>
							</Table.Header>
							<Table.Body>
								{#each selectedAttempts as attempt (attempt.id)}
									<Table.Row>
										<Table.Cell class="font-mono text-xs">{attempt.attempt_no}</Table.Cell>
										<Table.Cell><StatusBadge status={attempt.outcome} /></Table.Cell>
										<Table.Cell class="font-mono text-xs">{attempt.status_code ?? '—'}</Table.Cell>
										<Table.Cell class="max-w-[14rem] truncate text-xs text-muted-foreground" title={attempt.error ?? ''}>{attempt.error || '—'}</Table.Cell>
										<Table.Cell class="text-right font-mono text-xs">{attempt.duration_ms ?? '—'}</Table.Cell>
										<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(attempt.created_at)}</Table.Cell>
									</Table.Row>
								{/each}
							</Table.Body>
						</Table.Root>
					{/if}
				</div>
			{/if}
		</div>
	</Sheet.Content>
</Sheet.Root>

<SecretDialog bind:open={secretOpen} title={secretTitle} description="Use this secret to verify FluxPay-Signature over timestamp + '.' + raw_body." secret={secretValue} label="Webhook secret" />

<ConfirmDialog
	bind:open={deleteOpen}
	title="Disable webhook endpoint?"
	description={`${deleteTarget?.url ?? 'This endpoint'} will stop receiving new deliveries. Existing delivery history remains available.`}
	confirmLabel="Disable endpoint"
	cancelLabel="Keep enabled"
	pending={deleting}
	onConfirm={confirmDelete}
/>

<ConfirmDialog
	bind:open={rotateOpen}
	title="Rotate signing secret?"
	description={`${rotateTarget?.url ?? 'This endpoint'} will sign new deliveries with a new secret. The old secret stops being used for new deliveries.`}
	confirmLabel="Rotate secret"
	cancelLabel="Cancel"
	pending={rotating}
	onConfirm={confirmRotate}
/>

<ConfirmDialog
	bind:open={replayOpen}
	title="Replay webhook delivery?"
	description={`Delivery ${replayTarget?.id ?? ''} will be queued again with the same logical event ID and a fresh timestamp/signature. Receivers must deduplicate by event ID.`}
	confirmLabel="Queue replay"
	cancelLabel="Cancel"
	pending={replaying}
	onConfirm={confirmReplay}
/>
