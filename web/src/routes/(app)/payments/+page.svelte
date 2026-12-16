<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Select from '#lib/components/ui/select/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import * as Alert from '#lib/components/ui/alert/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Textarea } from '#lib/components/ui/textarea/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import CreditCardIcon from '@lucide/svelte/icons/credit-card';
	import ChevronLeftIcon from '@lucide/svelte/icons/chevron-left';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import ArrowUpRightIcon from '@lucide/svelte/icons/arrow-up-right';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import PlusIcon from '@lucide/svelte/icons/plus';
	import InfoIcon from '@lucide/svelte/icons/info';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import StatusBadge from '#lib/components/shared/StatusBadge.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import CopyButton from '#lib/components/shared/CopyButton.svelte';
	import { ApiError } from '#lib/api/errors.js';
	import { apiDownload, apiFetch } from '#lib/api/client.js';
	import { toastError, toastSuccess } from '#lib/feedback.js';
	import { downloadBlob, formatDate, formatMoney, idempotencyKey, statusLabel } from '#lib/format.js';
	import type { ApiEnvelope, Payment, PaymentCreated } from '#lib/types.js';

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
	const role = $derived(page.data.role);
	const statuses = ['', 'REQUIRES_PAYMENT', 'PROCESSING', 'AUTHORIZED', 'SUCCEEDED', 'CANCELED', 'EXPIRED'];
	let draft = $state({ status: '', order_ref: '', created_from: '', created_before: '' });
	let applied = $state({ status: '', order_ref: '', created_from: '', created_before: '' });
	let payments = $state<Payment[]>([]);
	let nextCursor = $state<string | null>(null);
	let cursorStack = $state<(string | null)[]>([null]);
	let pageIndex = $state(0);
	let loading = $state(true);
	let error = $state<unknown>(null);
	let validationError = $state<string | null>(null);
	let lastLoadedKey = $state('');
	let exporting = $state(false);

	let createOpen = $state(false);
	let orderRef = $state('');
	let amountInput = $state('');
	let captureMode = $state<'AUTOMATIC' | 'MANUAL'>('AUTOMATIC');
	let description = $state('');
	let orderRefError = $state<string | null>(null);
	let amountError = $state<string | null>(null);
	let createError = $state<unknown>(null);
	let creating = $state(false);
	let createAttemptKey = $state<string | null>(null);
	let createAttemptPayload = $state<string | null>(null);
	let createdPayment = $state<PaymentCreated | null>(null);

	const createdCheckoutUrl = $derived.by(() => {
		if (!createdPayment) return '';
		try {
			const parsed = new URL(createdPayment.checkout_url, typeof window !== 'undefined' ? window.location.origin : 'http://localhost');
			if (parsed.pathname.startsWith('/checkout/')) {
				const path = `${parsed.pathname}${parsed.search}`;
				return typeof window !== 'undefined' ? new URL(path, window.location.origin).toString() : path;
			}
		} catch {
			// Fall back to the server-provided checkout URL.
		}
		return createdPayment.checkout_url;
	});

	const cursor = $derived(cursorStack[pageIndex] ?? null);
	const activeFilterCount = $derived(
		[applied.status, applied.order_ref, applied.created_from, applied.created_before].filter(Boolean).length
	);

	function toIso(value: string): string | null {
		if (!value) return null;
		const date = new Date(value);
		if (Number.isNaN(date.getTime())) return null;
		return date.toISOString();
	}

	function queryFor(filters: typeof applied, cursorValue: string | null): string {
		const params = new URLSearchParams();
		params.set('limit', '25');
		if (filters.status) params.set('status', filters.status);
		if (filters.order_ref.trim()) params.set('order_ref', filters.order_ref.trim());
		const from = toIso(filters.created_from);
		const before = toIso(filters.created_before);
		if (from) params.set('created_from', from);
		if (before) params.set('created_before', before);
		if (from && before && from >= before) throw new Error('created_from must be before created_before.');
		if (cursorValue) params.set('cursor', cursorValue);
		return params.toString();
	}

	async function load(id: string, filters: typeof applied, cursorValue: string | null, signal?: AbortSignal) {
		loading = true;
		error = null;
		validationError = null;
		try {
			const key = queryFor(filters, cursorValue);
			const response = await apiFetch<{ data: Payment[]; next_cursor: string | null }>(`/payments?${key}`, {
				merchantId: id,
				signal
			});
			payments = response.data;
			nextCursor = response.next_cursor;
			lastLoadedKey = key;
		} catch (err) {
			if (signal?.aborted) return;
			if (err instanceof Error && err.message.includes('created_from')) {
				validationError = err.message;
			} else {
				error = err;
				toastError(err, 'Could not load payments');
			}
		} finally {
			if (!signal?.aborted) loading = false;
		}
	}

	function applyFilters(event?: SubmitEvent) {
		event?.preventDefault();
		validationError = null;
		const from = toIso(draft.created_from);
		const before = toIso(draft.created_before);
		if (draft.created_from && !from) {
			validationError = 'Enter a valid created-from date.';
			return;
		}
		if (draft.created_before && !before) {
			validationError = 'Enter a valid created-before date.';
			return;
		}
		if (from && before && from >= before) {
			validationError = 'created_from must be before created_before.';
			return;
		}
		applied = { ...draft };
		cursorStack = [null];
		pageIndex = 0;
	}

	function resetFilters() {
		draft = { status: '', order_ref: '', created_from: '', created_before: '' };
		applied = { ...draft };
		cursorStack = [null];
		pageIndex = 0;
		validationError = null;
	}

	function nextPage() {
		if (!nextCursor) return;
		const nextStack = [...cursorStack];
		nextStack[pageIndex + 1] = nextCursor;
		cursorStack = nextStack;
		pageIndex += 1;
	}

	function previousPage() {
		if (pageIndex === 0) return;
		pageIndex -= 1;
	}

	async function exportPayments() {
		if (!merchantId || exporting) return;
		exporting = true;
		try {
			const params = new URLSearchParams(queryFor(applied, null));
			params.delete('limit');
			const blob = await apiDownload(`/payments/export?${params.toString()}`, merchantId);
			downloadBlob(blob, 'fluxpay-payments.csv');
			toastSuccess('Payments CSV exported');
		} catch (err) {
			toastError(err, 'Could not export payments');
		} finally {
			exporting = false;
		}
	}

	function openCreate() {
		orderRef = '';
		amountInput = '';
		captureMode = 'AUTOMATIC';
		description = '';
		orderRefError = null;
		amountError = null;
		createError = null;
		createAttemptKey = null;
		createAttemptPayload = null;
		createdPayment = null;
		createOpen = true;
	}

	async function submitCreate(event: SubmitEvent) {
		event.preventDefault();
		if (!merchantId || creating) return;
		orderRefError = null;
		amountError = null;
		createError = null;
		const trimmedOrder = orderRef.trim();
		const amountNumber = Number(amountInput);
		let invalid = false;
		if (!trimmedOrder) {
			orderRefError = 'Order reference is required.';
			invalid = true;
		}
		if (!Number.isInteger(amountNumber) || amountNumber < 1 || amountNumber > 1_000_000_000) {
			amountError = 'Enter a whole-rupiah amount between 1 and 1,000,000,000.';
			invalid = true;
		}
		if (invalid) return;
		const trimmedDescription = description.trim();
		const payload = {
			order_ref: trimmedOrder,
			amount: amountNumber,
			currency: 'IDR',
			capture_mode: captureMode,
			...(trimmedDescription ? { description: trimmedDescription } : {})
		};
		const payloadKey = JSON.stringify(payload);
		if (payloadKey !== createAttemptPayload || !createAttemptKey) {
			createAttemptPayload = payloadKey;
			createAttemptKey = idempotencyKey('payment');
		}
		creating = true;
		try {
			const response = await apiFetch<ApiEnvelope<PaymentCreated>>('/payments', {
				merchantId,
				method: 'POST',
				idempotencyKey: createAttemptKey,
				body: payload
			});
			createdPayment = response.data;
			createAttemptKey = null;
			createAttemptPayload = null;
			toastSuccess('Payment intent created', `${response.data.order_ref} · ${formatMoney(response.data.amount)}`);
			cursorStack = [null];
			pageIndex = 0;
			await load(merchantId, applied, null);
		} catch (err) {
			const apiError = err instanceof ApiError ? err : null;
			if (apiError?.code === 'ORDER_ALREADY_EXISTS') {
				orderRefError = 'An intent with this order reference already exists for the active merchant.';
			} else if (apiError?.code === 'IDEMPOTENCY_CONFLICT') {
				createAttemptKey = null;
				createAttemptPayload = null;
				createError = err;
			} else if (apiError?.code === 'OWNER_MEMBERSHIP_REQUIRED') {
				createError = err;
			} else {
				createError = err;
			}
		} finally {
			creating = false;
		}
	}

	const filterKey = $derived(JSON.stringify(applied));
	$effect(() => {
		const id = merchantId;
		const key = filterKey;
		const cursorValue = cursor;
		void key;
		if (!browser || !id) return;
		const controller = new AbortController();
		void load(id, applied, cursorValue, controller.signal);
		return () => controller.abort();
	});
</script>

<PageHeader title="Payments" description="Payment intents for the active merchant. Create intents from the dashboard or the merchant API.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={exportPayments} disabled={exporting}>
			{#if exporting}<Spinner data-icon="inline-start" />{:else}<DownloadIcon data-icon="inline-start" />{/if}
			Export CSV
		</Button>
		{#if role === 'owner'}
			<Button class="nb-press border-2 border-border shadow-brutal-sm" onclick={openCreate}>
				<PlusIcon data-icon="inline-start" />New payment
			</Button>
		{/if}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={() => merchantId && load(merchantId, applied, cursor)} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
	{/snippet}
</PageHeader>

{#if role !== 'owner'}
	<Alert.Root>
		<InfoIcon />
		<Alert.Title>Viewer access is read-only</Alert.Title>
		<Alert.Description>You can inspect payments, attempts and refunds. Creating payment intents is limited to merchant owners.</Alert.Description>
	</Alert.Root>
{/if}

<Panel title="Filters" description="Filter by status, exact order reference, or creation window (UTC).">
	<form onsubmit={applyFilters} class="flex flex-col gap-4" novalidate>
		<Field.FieldGroup class="grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
			<Field.Field>
				<Field.FieldLabel for="filter-status">Status</Field.FieldLabel>
				<Select.Root type="single" value={draft.status} onValueChange={(value) => (draft.status = value)}>
					<Select.Trigger id="filter-status" class="h-9 w-full border-2 border-border bg-background shadow-brutal-sm">
						<Select.Value placeholder="Any status" />
					</Select.Trigger>
					<Select.Content>
						<Select.Group>
							{#each statuses as status (status)}
								<Select.Item value={status} label={status || 'Any status'}>{status || 'Any status'}</Select.Item>
							{/each}
						</Select.Group>
					</Select.Content>
				</Select.Root>
			</Field.Field>
			<Field.Field>
				<Field.FieldLabel for="filter-order">Order reference</Field.FieldLabel>
				<Input id="filter-order" bind:value={draft.order_ref} placeholder="Exact order_ref" />
			</Field.Field>
			<Field.Field>
				<Field.FieldLabel for="filter-from">Created from</Field.FieldLabel>
				<Input id="filter-from" type="datetime-local" bind:value={draft.created_from} />
			</Field.Field>
			<Field.Field>
				<Field.FieldLabel for="filter-before">Created before</Field.FieldLabel>
				<Input id="filter-before" type="datetime-local" bind:value={draft.created_before} />
			</Field.Field>
		</Field.FieldGroup>
		{#if validationError}
			<div class="text-sm font-medium text-destructive" role="alert">{validationError}</div>
		{/if}
		<div class="flex flex-wrap items-center gap-2">
			<Button type="submit" class="nb-press border-2 border-border shadow-brutal-sm">Apply filters</Button>
			<Button type="button" variant="outline" onclick={resetFilters} class="border-2 border-border shadow-brutal-sm">Clear</Button>
			{#if activeFilterCount > 0}
				<Badge variant="secondary" class="border border-border">{activeFilterCount} active filter{activeFilterCount === 1 ? '' : 's'}</Badge>
			{/if}
		</div>
	</form>
</Panel>

{#if error}
	<ErrorAlert {error} title="Could not load payments" retry={() => merchantId && load(merchantId, applied, cursor)} />
{/if}

<Panel title="Payment intents" description="Cursor page size 25, newest first.">
	{#snippet actions()}
		<Badge variant="outline" class="border-border bg-card font-mono text-xs">Page {pageIndex + 1}</Badge>
	{/snippet}
	{#if loading}
		<div class="flex flex-col gap-2">
			{#each [1, 2, 3, 4, 5] as row (row)}<Skeleton class="h-11" />{/each}
		</div>
	{:else if payments.length === 0}
		<Empty.Root>
			<Empty.Header>
				<Empty.Media variant="icon"><CreditCardIcon /></Empty.Media>
				<Empty.Title>No payments found</Empty.Title>
				<Empty.Description>
					{activeFilterCount > 0
						? 'No intent matches the current filters. Clear filters to see all payments.'
						: role === 'owner'
							? 'Create a payment intent with New payment, the merchant API, or the sample shop.'
							: 'No payment intents exist yet for this merchant.'}
				</Empty.Description>
			</Empty.Header>
			<Empty.Content>
				{#if activeFilterCount > 0}
					<Button variant="outline" onclick={resetFilters}>Clear filters</Button>
				{:else}
					<div class="flex max-w-full items-center gap-2 rounded border-2 border-border bg-muted p-2 font-mono text-xs">
						<code class="truncate">curl -X POST /api/v1/payments -H "Authorization: Bearer $KEY" -H "Idempotency-Key: order-1" -d '&#123;"order_ref":"order_1","amount":150000,"currency":"IDR","capture_mode":"AUTOMATIC"&#125;'</code>
						<CopyButton value={'curl -X POST /api/v1/payments -H "Authorization: Bearer $KEY" -H "Idempotency-Key: order-1" -H "Content-Type: application/json" -d \'{"order_ref":"order_1","amount":150000,"currency":"IDR","capture_mode":"AUTOMATIC"}\''} label="Copy curl example" />
					</div>
				{/if}
			</Empty.Content>
		</Empty.Root>
	{:else}
		<Table.Root>
			<Table.Header>
				<Table.Row>
					<Table.Head>Order ref</Table.Head>
					<Table.Head class="text-right">Amount</Table.Head>
					<Table.Head>Status</Table.Head>
					<Table.Head>Capture</Table.Head>
					<Table.Head>Created</Table.Head>
					<Table.Head class="w-16 text-right">Open</Table.Head>
				</Table.Row>
			</Table.Header>
			<Table.Body>
				{#each payments as payment (payment.id)}
					<Table.Row class="hover:bg-muted/60">
						<Table.Cell>
							<a href={`/payments/${payment.id}`} class="font-medium underline-offset-4 hover:underline">{payment.order_ref}</a>
							<div class="font-mono text-[0.7rem] text-muted-foreground">{payment.id}</div>
						</Table.Cell>
						<Table.Cell class="text-right font-mono text-xs tabular">{formatMoney(payment.amount)}</Table.Cell>
						<Table.Cell><StatusBadge status={payment.status} /></Table.Cell>
						<Table.Cell class="text-xs">{payment.capture_mode}</Table.Cell>
						<Table.Cell class="text-xs text-muted-foreground">{formatDate(payment.created_at)}</Table.Cell>
						<Table.Cell class="text-right">
							<Button variant="ghost" size="icon-sm" href={`/payments/${payment.id}`} aria-label={`Open payment ${payment.order_ref}`}>
								<ArrowUpRightIcon />
							</Button>
						</Table.Cell>
					</Table.Row>
				{/each}
			</Table.Body>
		</Table.Root>
	{/if}
	<div class="mt-4 flex items-center justify-between gap-2">
		<Button variant="outline" onclick={previousPage} disabled={pageIndex === 0 || loading} class="border-2 border-border shadow-brutal-sm">
			<ChevronLeftIcon data-icon="inline-start" />Previous
		</Button>
		<span class="text-xs text-muted-foreground">Showing {payments.length} payment{payments.length === 1 ? '' : 's'}</span>
		<Button variant="outline" onclick={nextPage} disabled={!nextCursor || loading} class="border-2 border-border shadow-brutal-sm">
			Next<ChevronRightIcon data-icon="inline-end" />
		</Button>
	</div>
	{#if lastLoadedKey}<span class="sr-only">Loaded query {lastLoadedKey}</span>{/if}
</Panel>

<Dialog.Root bind:open={createOpen}>
	<Dialog.Content class="border-2 border-border shadow-brutal-lg sm:max-w-lg">
		{#if createdPayment}
			<Dialog.Header>
				<Dialog.Title class="font-display text-lg">Payment intent created</Dialog.Title>
				<Dialog.Description>
					{createdPayment.order_ref} · {formatMoney(createdPayment.amount)} · status {statusLabel(createdPayment.status)}.
					Share or open the hosted checkout link to complete the sandbox payment.
				</Dialog.Description>
			</Dialog.Header>
			<div class="flex flex-col gap-3">
				<Alert.Root>
					<InfoIcon />
					<Alert.Title>Checkout link ready</Alert.Title>
					<Alert.Description>
						This is a sandbox intent. Opening the link shows the hosted checkout where the customer chooses a test method;
						payment status updates only after provider confirmation.
					</Alert.Description>
				</Alert.Root>
				<div class="flex flex-col gap-1">
					<span class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Checkout URL</span>
					<div class="flex items-center gap-2 rounded border-2 border-border bg-muted p-2">
						<code class="min-w-0 flex-1 break-all font-mono text-xs">{createdCheckoutUrl}</code>
						<CopyButton value={createdCheckoutUrl} label="Copy checkout URL" showLabel />
					</div>
				</div>
				<div class="rounded border-2 border-border bg-card p-3 text-xs">
					<div class="font-mono text-muted-foreground">{createdPayment.id}</div>
					<div class="mt-1 flex flex-wrap items-center gap-2">
						<StatusBadge status={createdPayment.status} />
						<Badge variant="outline" class="border-border bg-card">{createdPayment.capture_mode}</Badge>
					</div>
				</div>
			</div>
			<Dialog.Footer>
				<Button variant="outline" class="border-2 border-border" onclick={() => (createOpen = false)}>Done</Button>
				<Button variant="outline" class="border-2 border-border" href={`/payments/${createdPayment.id}`} onclick={() => (createOpen = false)}>View payment</Button>
				<Button class="border-2 border-border shadow-brutal-sm" href={createdCheckoutUrl} target="_blank" rel="noopener noreferrer">
					Open checkout<ArrowUpRightIcon data-icon="inline-end" />
				</Button>
			</Dialog.Footer>
		{:else}
			<Dialog.Header>
				<Dialog.Title class="font-display text-lg">Create payment intent</Dialog.Title>
				<Dialog.Description>Create a sandbox payment intent and hosted checkout link for the active merchant.</Dialog.Description>
			</Dialog.Header>
			<form onsubmit={submitCreate} class="flex flex-col gap-4" novalidate>
				{#if createError}<ErrorAlert error={createError} title="Could not create payment" />{/if}
				<Field.FieldGroup>
					<Field.Field data-invalid={orderRefError ? 'true' : undefined}>
						<Field.FieldLabel for="create-order-ref">Order reference</Field.FieldLabel>
						<Input
							id="create-order-ref"
							bind:value={orderRef}
							placeholder="order-001"
							autocomplete="off"
							aria-invalid={orderRefError ? 'true' : undefined}
							aria-describedby={orderRefError ? 'create-order-ref-error' : undefined}
						/>
						{#if orderRefError}
							<Field.FieldDescription id="create-order-ref-error" class="text-destructive">{orderRefError}</Field.FieldDescription>
						{:else}
							<Field.FieldDescription>Unique per merchant. Duplicate references are rejected.</Field.FieldDescription>
						{/if}
					</Field.Field>
					<Field.Field data-invalid={amountError ? 'true' : undefined}>
						<Field.FieldLabel for="create-amount">Amount (IDR)</Field.FieldLabel>
						<Input
							id="create-amount"
							type="number"
							min="1"
							max="1000000000"
							step="1"
							bind:value={amountInput}
							placeholder="150000"
							aria-invalid={amountError ? 'true' : undefined}
							aria-describedby={amountError ? 'create-amount-error' : undefined}
						/>
						{#if amountError}
							<Field.FieldDescription id="create-amount-error" class="text-destructive">{amountError}</Field.FieldDescription>
						{:else}
							<Field.FieldDescription>Whole rupiah, 1 to 1,000,000,000 IDR. Currency is IDR.</Field.FieldDescription>
						{/if}
					</Field.Field>
					<Field.Field>
						<Field.FieldLabel for="create-capture-mode">Capture mode</Field.FieldLabel>
						<Select.Root type="single" value={captureMode} onValueChange={(value) => (captureMode = value as 'AUTOMATIC' | 'MANUAL')}>
							<Select.Trigger id="create-capture-mode" class="h-9 w-full border-2 border-border bg-background shadow-brutal-sm">
								<Select.Value placeholder="Select capture mode" />
							</Select.Trigger>
							<Select.Content>
								<Select.Group>
									<Select.Item value="AUTOMATIC" label="Automatic">Automatic — capture immediately after confirmation</Select.Item>
									<Select.Item value="MANUAL" label="Manual">Manual — authorize first, then capture from the API</Select.Item>
								</Select.Group>
							</Select.Content>
						</Select.Root>
						<Field.FieldDescription>Manual CARD_TEST authorizes first; full capture or cancel is then requested via the payment API.</Field.FieldDescription>
					</Field.Field>
					<Field.Field>
						<Field.FieldLabel for="create-description">Description <span class="text-muted-foreground">(optional)</span></Field.FieldLabel>
						<Textarea id="create-description" bind:value={description} placeholder="Demo purchase" rows={2} />
					</Field.Field>
				</Field.FieldGroup>
				<Dialog.Footer>
					<Button type="button" variant="outline" class="border-2 border-border" onclick={() => (createOpen = false)} disabled={creating}>Cancel</Button>
					<Button type="submit" disabled={creating} class="border-2 border-border shadow-brutal-sm">
						{#if creating}<Spinner data-icon="inline-start" />Creating…{:else}<PlusIcon data-icon="inline-start" />{/if}
						Create payment
					</Button>
				</Dialog.Footer>
			</form>
		{/if}
	</Dialog.Content>
</Dialog.Root>

