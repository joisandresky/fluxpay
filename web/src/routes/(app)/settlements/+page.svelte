<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import LandmarkIcon from '@lucide/svelte/icons/landmark';
	import ArrowUpRightIcon from '@lucide/svelte/icons/arrow-up-right';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import StatusBadge from '#lib/components/shared/StatusBadge.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import CopyButton from '#lib/components/shared/CopyButton.svelte';
	import { apiDownload, apiFetch } from '#lib/api/client.js';
	import { toastError, toastInfo, toastPending, toastSuccess } from '#lib/feedback.js';
	import { downloadBlob, formatDate, formatMoney } from '#lib/format.js';
	import type { ApiEnvelope, Settlement, SettlementItem } from '#lib/types.js';

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
	let settlements = $state<Settlement[]>([]);
	let loading = $state(true);
	let error = $state<unknown>(null);
	let selected = $state<Settlement | null>(null);
	let selectedItems = $state<SettlementItem[]>([]);
	let selectedOpen = $state(false);
	let detailLoading = $state(false);
	let exporting = $state(false);
	let detailError = $state<unknown>(null);
	let timer: ReturnType<typeof setInterval> | undefined;

	async function load(id: string, silent = false, signal?: AbortSignal) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const response = await apiFetch<{ data: Settlement[]; next_cursor: string | null }>('/settlements', {
				merchantId: id,
				signal
			});
			settlements = response.data;
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'Settlement refresh failed');
			else {
				error = err;
				toastError(err, 'Could not load settlements');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	async function exportSettlements() {
		if (!merchantId || exporting) return;
		exporting = true;
		try {
			const blob = await apiDownload('/settlements/export', merchantId);
			downloadBlob(blob, 'fluxpay-settlements.csv');
			toastSuccess('Settlements CSV exported');
		} catch (err) {
			toastError(err, 'Could not export settlements');
		} finally {
			exporting = false;
		}
	}

	async function loadDetail(id: string, settlement: Settlement, silent = false) {
		if (!silent) {
			detailLoading = true;
			detailError = null;
		}
		try {
			const response = await apiFetch<ApiEnvelope<Settlement>>(`/settlements/${encodeURIComponent(settlement.id)}`, {
				merchantId: id
			});
			selected = response.data;
			selectedItems = response.data.items ?? [];
		} catch (err) {
			detailError = err;
			if (!silent) toastError(err, 'Could not load settlement detail');
		} finally {
			detailLoading = false;
		}
	}

	async function openDetail(settlement: Settlement) {
		selected = settlement;
		selectedItems = settlement.items ?? [];
		selectedOpen = true;
		if (merchantId) await loadDetail(merchantId, settlement);
	}

	function refresh() {
		if (!merchantId) return;
		toastInfo('Refreshing settlements');
		void load(merchantId);
		if (selected) void loadDetail(merchantId, selected, true);
	}

	$effect(() => {
		const id = merchantId;
		if (!browser || !id) return;
		const controller = new AbortController();
		void load(id, false, controller.signal);
		return () => controller.abort();
	});

	const hasPending = $derived(settlements.some((settlement) => ['REQUESTED', 'PROCESSING'].includes(settlement.status)));
	const selectedPending = $derived(selected !== null && ['REQUESTED', 'PROCESSING'].includes(selected.status));
	$effect(() => {
		const id = merchantId;
		const pending = hasPending;
		if (!browser || !id || !pending) {
			if (timer) {
				clearInterval(timer);
				timer = undefined;
			}
			return;
		}
		timer = setInterval(() => {
			if (document.visibilityState === 'visible') void load(id, true);
		}, 3000);
		return () => {
			if (timer) {
				clearInterval(timer);
				timer = undefined;
			}
		};
	});
	$effect(() => {
		const id = merchantId;
		const current = selected;
		if (!browser || !id || !current || !selectedOpen || !selectedPending) return;
		const interval = setInterval(() => {
			if (document.visibilityState === 'visible' && selected) void loadDetail(id, selected, true);
		}, 3000);
		return () => clearInterval(interval);
	});
</script>

<PageHeader title="Settlements" description="Simulated settlements scheduled automatically from the verified provider report. Each capture settles at most once.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={exportSettlements} disabled={exporting}>
			{#if exporting}<Spinner data-icon="inline-start" />{:else}<DownloadIcon data-icon="inline-start" />{/if}
			Export CSV
		</Button>
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={refresh} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
	{/snippet}
</PageHeader>

{#if error}
	<ErrorAlert {error} title="Could not load settlements" retry={refresh} />
{/if}

<Panel title="Settlement history" description="Fee basis points are snapshotted on the payment intent; fee is floored on net eligible amount.">
	{#if loading}
		<div class="flex flex-col gap-2">
			{#each [1, 2, 3, 4] as row (row)}<Skeleton class="h-11" />{/each}
		</div>
	{:else if settlements.length === 0}
		<Empty.Root>
			<Empty.Header>
				<Empty.Media variant="icon"><LandmarkIcon /></Empty.Media>
				<Empty.Title>No settlements yet</Empty.Title>
				<Empty.Description>A captured payment becomes eligible after the worker reconciles the provider report and no pre-settlement refund is unresolved.</Empty.Description>
			</Empty.Header>
		</Empty.Root>
	{:else}
		<Table.Root>
			<Table.Header>
				<Table.Row>
					<Table.Head>Settlement</Table.Head>
					<Table.Head>Provider</Table.Head>
					<Table.Head class="text-right">Eligible</Table.Head>
					<Table.Head class="text-right">Fee bps</Table.Head>
					<Table.Head class="text-right">Fee</Table.Head>
					<Table.Head class="text-right">Net</Table.Head>
					<Table.Head>Status</Table.Head>
					<Table.Head>Created</Table.Head>
					<Table.Head class="w-16 text-right">Open</Table.Head>
				</Table.Row>
			</Table.Header>
			<Table.Body>
				{#each settlements as settlement (settlement.id)}
					<Table.Row class="hover:bg-muted/60">
						<Table.Cell class="font-mono text-xs">{settlement.id}</Table.Cell>
						<Table.Cell class="text-xs">{settlement.provider_id}</Table.Cell>
						<Table.Cell class="text-right font-mono text-xs tabular">{formatMoney(settlement.eligible_amount, settlement.currency)}</Table.Cell>
						<Table.Cell class="text-right font-mono text-xs tabular">{settlement.fee_bps}</Table.Cell>
						<Table.Cell class="text-right font-mono text-xs tabular">{formatMoney(settlement.fee_amount, settlement.currency)}</Table.Cell>
						<Table.Cell class="text-right font-mono text-xs tabular">{formatMoney(settlement.net_amount, settlement.currency)}</Table.Cell>
						<Table.Cell><StatusBadge status={settlement.status} /></Table.Cell>
						<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(settlement.created_at)}</Table.Cell>
						<Table.Cell class="text-right">
							<Button variant="ghost" size="icon-sm" onclick={() => openDetail(settlement)} aria-label={`Open settlement ${settlement.id}`}>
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
	<Sheet.Content side="right" class="w-full overflow-y-auto border-l-2 border-border sm:max-w-2xl">
		<Sheet.Header>
			<Sheet.Title class="font-display text-lg">Settlement detail</Sheet.Title>
			<Sheet.Description>Active item lines and platform fee for this settlement.</Sheet.Description>
		</Sheet.Header>
		<div class="flex flex-col gap-4 px-4 pb-6">
			{#if detailError}
				<ErrorAlert error={detailError} title="Could not load settlement detail" retry={() => selected && merchantId && loadDetail(merchantId, selected)} />
			{:else if detailLoading && !selected}
				<Skeleton class="h-40" />
			{:else if selected}
				<div class="flex items-center justify-between gap-2">
					<span class="font-mono text-lg font-bold tabular">{formatMoney(selected.net_amount, selected.currency)}</span>
					<StatusBadge status={selected.status} />
				</div>
				<dl class="grid grid-cols-[9rem_1fr] gap-x-3 gap-y-2 text-sm">
					<dt class="text-muted-foreground">Settlement ID</dt>
					<dd class="flex items-center gap-1 break-all font-mono text-xs">{selected.id}<CopyButton value={selected.id} label="Copy settlement ID" /></dd>
					<dt class="text-muted-foreground">Provider</dt>
					<dd>{selected.provider_id}</dd>
					<dt class="text-muted-foreground">Eligible amount</dt>
					<dd class="font-mono text-xs tabular">{formatMoney(selected.eligible_amount, selected.currency)}</dd>
					<dt class="text-muted-foreground">Fee</dt>
					<dd class="font-mono text-xs tabular">{formatMoney(selected.fee_amount, selected.currency)} ({selected.fee_bps} bps)</dd>
					<dt class="text-muted-foreground">Net amount</dt>
					<dd class="font-mono text-xs tabular">{formatMoney(selected.net_amount, selected.currency)}</dd>
					<dt class="text-muted-foreground">Created</dt>
					<dd class="font-mono text-xs">{formatDate(selected.created_at)}</dd>
					<dt class="text-muted-foreground">Updated</dt>
					<dd class="font-mono text-xs">{formatDate(selected.updated_at)}</dd>
				</dl>
				{#if selectedPending}
					<div class="flex items-center gap-2 rounded border-2 border-border bg-muted p-3 text-sm" aria-live="polite">
						<Spinner class="size-4" />Waiting for provider settlement confirmation. Status refreshes automatically.
					</div>
				{/if}
				<div>
					<h3 class="mb-2 font-display text-sm font-bold">Capture items</h3>
					{#if selectedItems.length === 0}
						<p class="text-sm text-muted-foreground">No active items.</p>
					{:else}
						<Table.Root>
							<Table.Header>
								<Table.Row>
									<Table.Head>Capture</Table.Head>
									<Table.Head class="text-right">Gross</Table.Head>
									<Table.Head class="text-right">Refunded before</Table.Head>
									<Table.Head class="text-right">Eligible</Table.Head>
									<Table.Head class="text-right">Fee</Table.Head>
									<Table.Head class="text-right">Net</Table.Head>
								</Table.Row>
							</Table.Header>
							<Table.Body>
								{#each selectedItems as item (item.capture_id)}
									<Table.Row>
										<Table.Cell class="font-mono text-[0.7rem]">{item.capture_id}</Table.Cell>
										<Table.Cell class="text-right font-mono text-xs">{formatMoney(item.gross_amount)}</Table.Cell>
										<Table.Cell class="text-right font-mono text-xs">{formatMoney(item.refunded_before_settlement)}</Table.Cell>
										<Table.Cell class="text-right font-mono text-xs">{formatMoney(item.eligible_amount)}</Table.Cell>
										<Table.Cell class="text-right font-mono text-xs">{formatMoney(item.fee_amount)}</Table.Cell>
										<Table.Cell class="text-right font-mono text-xs">{formatMoney(item.net_amount)}</Table.Cell>
									</Table.Row>
								{/each}
							</Table.Body>
						</Table.Root>
					{/if}
				</div>
				<Button variant="outline" class="w-fit border-2 border-border shadow-brutal-sm" onclick={() => selected && merchantId && loadDetail(merchantId, selected)}>
					<RefreshCwIcon data-icon="inline-start" />Refresh detail
				</Button>
			{/if}
		</div>
	</Sheet.Content>
</Sheet.Root>
