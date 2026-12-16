<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
	import ArrowUpRightIcon from '@lucide/svelte/icons/arrow-up-right';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import StatusBadge from '#lib/components/shared/StatusBadge.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import CopyButton from '#lib/components/shared/CopyButton.svelte';
	import { apiDownload, apiFetch } from '#lib/api/client.js';
	import { toastError, toastInfo, toastSuccess } from '#lib/feedback.js';
	import { downloadBlob, formatDate, formatMoney } from '#lib/format.js';
	import type { ApiEnvelope, Refund } from '#lib/types.js';

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
	let draftPaymentId = $state('');
	let appliedPaymentId = $state('');
	let refunds = $state<Refund[]>([]);
	let loading = $state(true);
	let error = $state<unknown>(null);
	let selected = $state<Refund | null>(null);
	let selectedOpen = $state(false);
	let detailLoading = $state(false);
	let detailError = $state<unknown>(null);
	let exporting = $state(false);
	let timer: ReturnType<typeof setInterval> | undefined;

	async function load(id: string, paymentFilter: string, silent = false, signal?: AbortSignal) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const params = new URLSearchParams();
			if (paymentFilter.trim()) params.set('payment_id', paymentFilter.trim());
			const query = params.toString();
			const response = await apiFetch<{ data: Refund[]; next_cursor: string | null }>(
				`/refunds${query ? `?${query}` : ''}`,
				{ merchantId: id, signal }
			);
			refunds = response.data;
			if (selected && !silent) {
				const current = refunds.find((refund) => refund.id === selected?.id);
				if (current) selected = current;
			}
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'Refund list refresh failed');
			else {
				error = err;
				toastError(err, 'Could not load refunds');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	function applyFilter(event: SubmitEvent) {
		event.preventDefault();
		appliedPaymentId = draftPaymentId;
	}

	function clearFilter() {
		draftPaymentId = '';
		appliedPaymentId = '';
	}

	async function exportRefunds() {
		if (!merchantId || exporting) return;
		exporting = true;
		try {
			const params = new URLSearchParams();
			if (appliedPaymentId) params.set('payment_id', appliedPaymentId);
			const blob = await apiDownload(`/refunds/export?${params.toString()}`, merchantId);
			downloadBlob(blob, 'fluxpay-refunds.csv');
			toastSuccess('Refunds CSV exported');
		} catch (err) {
			toastError(err, 'Could not export refunds');
		} finally {
			exporting = false;
		}
	}

	async function openDetail(refund: Refund) {
		selected = refund;
		selectedOpen = true;
		detailError = null;
		if (!merchantId) return;
		detailLoading = true;
		try {
			const response = await apiFetch<ApiEnvelope<Refund>>(`/refunds/${encodeURIComponent(refund.id)}`, {
				merchantId
			});
			selected = response.data;
		} catch (err) {
			detailError = err;
			toastError(err, 'Could not load refund detail');
		} finally {
			detailLoading = false;
		}
	}

	async function refreshDetailSilent() {
		if (!merchantId || !selected) return;
		try {
			const response = await apiFetch<ApiEnvelope<Refund>>(`/refunds/${encodeURIComponent(selected.id)}`, {
				merchantId
			});
			selected = response.data;
		} catch {
			// background refresh failures are surfaced through the list refresh toast
		}
	}

	$effect(() => {
		const id = merchantId;
		const filter = appliedPaymentId;
		if (!browser || !id) return;
		const controller = new AbortController();
		void load(id, filter, false, controller.signal);
		return () => controller.abort();
	});

	const hasPending = $derived(refunds.some((refund) => ['REQUESTED', 'PROCESSING'].includes(refund.status)));
	$effect(() => {
		const id = merchantId;
		const filter = appliedPaymentId;
		const pending = hasPending;
		if (!browser || !id || !pending) {
			if (timer) {
				clearInterval(timer);
				timer = undefined;
			}
			return;
		}
		timer = setInterval(() => {
			if (document.visibilityState === 'visible') void load(id, filter, true);
		}, 3000);
		return () => {
			if (timer) {
				clearInterval(timer);
				timer = undefined;
			}
		};
	});

	$effect(() => {
		const current = selected;
		if (!browser || !current || !selectedOpen) return;
		if (!['REQUESTED', 'PROCESSING'].includes(current.status)) return;
		const interval = setInterval(() => {
			if (document.visibilityState === 'visible') void refreshDetailSilent();
		}, 3000);
		return () => clearInterval(interval);
	});
</script>

<PageHeader title="Refunds" description="Refund requests for the active merchant. Pending refunds keep their reserved capacity until the provider confirms or fails.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={exportRefunds} disabled={exporting}>
			{#if exporting}<Spinner data-icon="inline-start" />{:else}<DownloadIcon data-icon="inline-start" />{/if}
			Export CSV
		</Button>
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={() => merchantId && load(merchantId, appliedPaymentId)} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
	{/snippet}
</PageHeader>

<Panel title="Filter" description="Optional exact payment ID filter.">
	<form onsubmit={applyFilter} class="flex flex-wrap items-end gap-3">
		<Field.Field class="min-w-[16rem] flex-1">
			<Field.FieldLabel for="refund-payment-filter">Payment ID</Field.FieldLabel>
			<Input id="refund-payment-filter" bind:value={draftPaymentId} placeholder="01…" />
		</Field.Field>
		<Button type="submit" class="border-2 border-border shadow-brutal-sm">Filter</Button>
		<Button type="button" variant="outline" onclick={clearFilter} class="border-2 border-border shadow-brutal-sm">Clear</Button>
		{#if appliedPaymentId}<Badge variant="secondary" class="border border-border">Filtered to one payment</Badge>{/if}
	</form>
</Panel>

{#if error}
	<ErrorAlert {error} title="Could not load refunds" retry={() => merchantId && load(merchantId, appliedPaymentId)} />
{/if}

<Panel title="Refund requests" description="Newest first. Refunds are available only after a payment is captured.">
	{#if loading}
		<div class="flex flex-col gap-2">
			{#each [1, 2, 3, 4] as row (row)}<Skeleton class="h-11" />{/each}
		</div>
	{:else if refunds.length === 0}
		<Empty.Root>
			<Empty.Header>
				<Empty.Media variant="icon"><RotateCcwIcon /></Empty.Media>
				<Empty.Title>No refunds found</Empty.Title>
				<Empty.Description>
					{appliedPaymentId ? 'No refund exists for that payment. Clear the filter to see all refunds.' : 'Open a captured payment and request a refund from its detail page.'}
				</Empty.Description>
			</Empty.Header>
			<Empty.Content>
				{#if appliedPaymentId}
					<Button variant="outline" onclick={clearFilter}>Clear filter</Button>
				{:else}
					<Button variant="outline" href="/payments">Browse payments</Button>
				{/if}
			</Empty.Content>
		</Empty.Root>
	{:else}
		<Table.Root>
			<Table.Header>
				<Table.Row>
					<Table.Head>Refund ID</Table.Head>
					<Table.Head>Payment</Table.Head>
					<Table.Head class="text-right">Amount</Table.Head>
					<Table.Head>Status</Table.Head>
					<Table.Head>Funding</Table.Head>
					<Table.Head>Created</Table.Head>
					<Table.Head class="w-16 text-right">Open</Table.Head>
				</Table.Row>
			</Table.Header>
			<Table.Body>
				{#each refunds as refund (refund.id)}
					<Table.Row class="hover:bg-muted/60">
						<Table.Cell class="font-mono text-xs">{refund.id}</Table.Cell>
						<Table.Cell>
							<a class="text-xs font-medium underline-offset-4 hover:underline" href={`/payments/${refund.payment_id}`}>{refund.payment_id}</a>
						</Table.Cell>
						<Table.Cell class="text-right font-mono text-xs tabular">{formatMoney(refund.amount, refund.currency)}</Table.Cell>
						<Table.Cell><StatusBadge status={refund.status} /></Table.Cell>
						<Table.Cell class="text-xs">{refund.funding_bucket}</Table.Cell>
						<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(refund.created_at)}</Table.Cell>
						<Table.Cell class="text-right">
							<Button variant="ghost" size="icon-sm" onclick={() => openDetail(refund)} aria-label={`Open refund ${refund.id}`}>
								<ArrowUpRightIcon />
							</Button>
						</Table.Cell>
					</Table.Row>
				{/each}
			</Table.Body>
		</Table.Root>
	{/if}
</Panel>

<Sheet.Root bind:open={selectedOpen}>
	<Sheet.Content side="right" class="w-full overflow-y-auto border-l-2 border-border sm:max-w-lg">
		<Sheet.Header>
			<Sheet.Title class="font-display text-lg">Refund detail</Sheet.Title>
			<Sheet.Description>Authoritative status from the primary API.</Sheet.Description>
		</Sheet.Header>
		<div class="flex flex-col gap-4 px-4 pb-6">
			{#if detailError}
				<ErrorAlert error={detailError} title="Could not load refund detail" retry={() => selected && openDetail(selected)} />
			{:else if detailLoading && !selected}
				<Skeleton class="h-40" />
			{:else if selected}
				<div class="flex items-center justify-between gap-2">
					<span class="font-mono text-lg font-bold tabular">{formatMoney(selected.amount, selected.currency)}</span>
					<StatusBadge status={selected.status} />
				</div>
				<dl class="grid grid-cols-[8rem_1fr] gap-x-3 gap-y-2 text-sm">
					<dt class="text-muted-foreground">Refund ID</dt>
					<dd class="flex items-center gap-1 break-all font-mono text-xs">{selected.id}<CopyButton value={selected.id} label="Copy refund ID" /></dd>
					<dt class="text-muted-foreground">Payment ID</dt>
					<dd class="break-all font-mono text-xs"><a class="underline underline-offset-4" href={`/payments/${selected.payment_id}`}>{selected.payment_id}</a></dd>
					<dt class="text-muted-foreground">Funding bucket</dt>
					<dd class="text-sm">{selected.funding_bucket}</dd>
					<dt class="text-muted-foreground">Reason</dt>
					<dd class="text-sm">{selected.reason || '—'}</dd>
					<dt class="text-muted-foreground">Created</dt>
					<dd class="font-mono text-xs">{formatDate(selected.created_at)}</dd>
					<dt class="text-muted-foreground">Updated</dt>
					<dd class="font-mono text-xs">{formatDate(selected.updated_at)}</dd>
				</dl>
				{#if ['REQUESTED', 'PROCESSING'].includes(selected.status)}
					<div class="flex items-center gap-2 rounded border-2 border-border bg-muted p-3 text-sm" aria-live="polite">
						<Spinner class="size-4" />
						Waiting for provider confirmation. This panel refreshes automatically; reservations stay in place until the outcome is definitive.
					</div>
				{/if}
				<Button variant="outline" class="w-fit border-2 border-border shadow-brutal-sm" onclick={() => selected && refreshDetailSilent()}>
					<RefreshCwIcon data-icon="inline-start" />Refresh detail
				</Button>
			{/if}
		</div>
	</Sheet.Content>
</Sheet.Root>
