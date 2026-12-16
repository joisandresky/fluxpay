<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Select from '#lib/components/ui/select/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import CreditCardIcon from '@lucide/svelte/icons/credit-card';
	import ChevronLeftIcon from '@lucide/svelte/icons/chevron-left';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import ArrowUpRightIcon from '@lucide/svelte/icons/arrow-up-right';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import StatusBadge from '#lib/components/shared/StatusBadge.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import CopyButton from '#lib/components/shared/CopyButton.svelte';
	import { apiFetch } from '#lib/api/client.js';
	import { toastError } from '#lib/feedback.js';
	import { formatDate, formatMoney } from '#lib/format.js';
	import type { Payment } from '#lib/types.js';

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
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

<PageHeader title="Payments" description="Payment intents for the active merchant. Create intents with a scoped API key or the sample merchant.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={() => merchantId && load(merchantId, applied, cursor)} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
	{/snippet}
</PageHeader>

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
						: 'Create an intent through the merchant API or sample shop, then refresh.'}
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
