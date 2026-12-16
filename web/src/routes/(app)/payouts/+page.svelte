<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import * as Alert from '#lib/components/ui/alert/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import HandCoinsIcon from '@lucide/svelte/icons/hand-coins';
	import InfoIcon from '@lucide/svelte/icons/info';
	import ArrowUpRightIcon from '@lucide/svelte/icons/arrow-up-right';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import StatusBadge from '#lib/components/shared/StatusBadge.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import CopyButton from '#lib/components/shared/CopyButton.svelte';
	import { ApiError } from '#lib/api/errors.js';
	import { apiDownload, apiFetch } from '#lib/api/client.js';
	import { toastError, toastInfo, toastPending, toastSuccess } from '#lib/feedback.js';
	import { downloadBlob, formatDate, formatMoney, idempotencyKey } from '#lib/format.js';
	import type { ApiEnvelope, BalanceSummary, Payout } from '#lib/types.js';

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
	const role = $derived(page.data.role);
	let payouts = $state<Payout[]>([]);
	let balances = $state<BalanceSummary | null>(null);
	let loading = $state(true);
	let error = $state<unknown>(null);
	let amount = $state('');
	let amountError = $state<string | null>(null);
	let formError = $state<unknown>(null);
	let submitting = $state(false);
	let attemptKey: string | null = null;
	let attemptPayload: string | null = null;
	let selected = $state<Payout | null>(null);
	let selectedOpen = $state(false);
	let detailLoading = $state(false);
	let detailError = $state<unknown>(null);
	let timer: ReturnType<typeof setInterval> | undefined;
	let exporting = $state(false);

	async function load(id: string, silent = false, signal?: AbortSignal) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const [payoutResponse, balanceResponse] = await Promise.all([
				apiFetch<{ data: Payout[]; next_cursor: string | null }>('/payouts', { merchantId: id, signal }),
				apiFetch<ApiEnvelope<BalanceSummary>>('/balances', { merchantId: id, signal })
			]);
			payouts = payoutResponse.data;
			balances = balanceResponse.data;
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'Payout refresh failed');
			else {
				error = err;
				toastError(err, 'Could not load payouts');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	async function exportPayouts() {
		if (!merchantId || exporting) return;
		exporting = true;
		try {
			const blob = await apiDownload('/payouts/export', merchantId);
			downloadBlob(blob, 'fluxpay-payouts.csv');
			toastSuccess('Payouts CSV exported');
		} catch (err) {
			toastError(err, 'Could not export payouts');
		} finally {
			exporting = false;
		}
	}

	async function submitPayout(event: SubmitEvent) {
		event.preventDefault();
		if (!merchantId || submitting) return;
		amountError = null;
		formError = null;
		const parsed = Number(amount);
		if (!Number.isInteger(parsed) || parsed < 1) {
			amountError = 'Enter a positive whole-rupiah amount.';
			return;
		}
		if (parsed > 1_000_000_000) {
			amountError = 'Amount must be 1,000,000,000 IDR or less.';
			return;
		}
		if (balances && parsed > balances.available) {
			amountError = `Amount exceeds available balance (${formatMoney(balances.available)}).`;
			return;
		}
		const payload = { amount: parsed };
		const payloadKey = JSON.stringify(payload);
		if (payloadKey !== attemptPayload || !attemptKey) {
			attemptPayload = payloadKey;
			attemptKey = idempotencyKey('payout');
		}
		submitting = true;
		try {
			const response = await apiFetch<ApiEnvelope<Payout>>('/payouts', {
				merchantId,
				method: 'POST',
				idempotencyKey: attemptKey,
				body: payload
			});
			toastPending('Payout requested', `${formatMoney(response.data.amount)} is reserved and waiting for provider confirmation.`);
			amount = '';
			attemptKey = null;
			attemptPayload = null;
			await load(merchantId, true);
		} catch (err) {
			const apiError = err instanceof ApiError ? err : null;
			if (apiError?.code === 'INSUFFICIENT_BALANCE') {
				amountError = 'Insufficient available balance for this payout.';
				await load(merchantId, true);
			} else {
				formError = err;
				toastError(err, 'Could not request payout');
			}
		} finally {
			submitting = false;
		}
	}

	async function openDetail(payout: Payout) {
		selected = payout;
		selectedOpen = true;
		detailError = null;
		if (!merchantId) return;
		detailLoading = true;
		try {
			const response = await apiFetch<ApiEnvelope<Payout>>(`/payouts/${encodeURIComponent(payout.id)}`, { merchantId });
			selected = response.data;
		} catch (err) {
			detailError = err;
			toastError(err, 'Could not load payout detail');
		} finally {
			detailLoading = false;
		}
	}

	function refresh() {
		if (!merchantId) return;
		toastInfo('Refreshing payouts');
		void load(merchantId);
	}

	$effect(() => {
		const id = merchantId;
		if (!browser || !id) return;
		const controller = new AbortController();
		void load(id, false, controller.signal);
		return () => controller.abort();
	});

	const hasPending = $derived(payouts.some((payout) => ['REQUESTED', 'PROCESSING'].includes(payout.status)));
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
</script>

<PageHeader title="Payouts" description="Request simulated payouts from settled available balance. Owner role is required for mutations.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={exportPayouts} disabled={exporting}>
			{#if exporting}<Spinner data-icon="inline-start" />{:else}<DownloadIcon data-icon="inline-start" />{/if}
			Export CSV
		</Button>
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={refresh} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
	{/snippet}
</PageHeader>

{#if error}
	<ErrorAlert {error} title="Could not load payouts" retry={refresh} />
{/if}

{#if role !== 'owner'}
	<Alert.Root>
		<InfoIcon />
		<Alert.Title>Viewer access is read-only</Alert.Title>
		<Alert.Description>You can inspect payout history and balances, but only an owner can request a payout.</Alert.Description>
	</Alert.Root>
{:else}
	<Panel title="Request payout" description={`Available balance: ${balances ? formatMoney(balances.available) : '…'}`}>
		{#if formError}<ErrorAlert error={formError} title="Could not request payout" class="mb-4" />{/if}
		<form onsubmit={submitPayout} class="flex flex-col gap-4" novalidate>
			<Field.FieldGroup class="grid gap-3 sm:grid-cols-[1fr_auto] sm:items-end">
				<Field.Field data-invalid={amountError ? 'true' : undefined}>
					<Field.FieldLabel for="payout-amount">Amount (IDR)</Field.FieldLabel>
					<Input id="payout-amount" type="number" min="1" step="1" bind:value={amount} aria-invalid={amountError ? 'true' : undefined} placeholder="98000" />
					{#if amountError}
						<Field.FieldDescription>{amountError}</Field.FieldDescription>
					{:else}
						<Field.FieldDescription>
							Whole rupiah. Positive amount up to your available balance{balances ? ` (${formatMoney(balances.available)})` : ''}.
						</Field.FieldDescription>
					{/if}
				</Field.Field>
				<Button type="submit" disabled={submitting} class="nb-press border-2 border-border shadow-brutal-sm">
					{#if submitting}<Spinner data-icon="inline-start" />Requesting…{:else}Request payout{/if}
				</Button>
			</Field.FieldGroup>
		</form>
	</Panel>
{/if}

<Panel title="Payout history" description="Reservations stay in place while a payout outcome is pending or unknown.">
	{#if loading}
		<div class="flex flex-col gap-2">
			{#each [1, 2, 3, 4] as row (row)}<Skeleton class="h-11" />{/each}
		</div>
	{:else if payouts.length === 0}
		<Empty.Root>
			<Empty.Header>
				<Empty.Media variant="icon"><HandCoinsIcon /></Empty.Media>
				<Empty.Title>No payouts yet</Empty.Title>
				<Empty.Description>After a payment settles, request a payout up to the available balance.</Empty.Description>
			</Empty.Header>
		</Empty.Root>
	{:else}
		<Table.Root>
			<Table.Header>
				<Table.Row>
					<Table.Head>Payout ID</Table.Head>
					<Table.Head class="text-right">Amount</Table.Head>
					<Table.Head>Status</Table.Head>
					<Table.Head>Created</Table.Head>
					<Table.Head>Updated</Table.Head>
					<Table.Head class="w-16 text-right">Open</Table.Head>
				</Table.Row>
			</Table.Header>
			<Table.Body>
				{#each payouts as payout (payout.id)}
					<Table.Row class="hover:bg-muted/60">
						<Table.Cell class="font-mono text-xs">{payout.id}</Table.Cell>
						<Table.Cell class="text-right font-mono text-xs tabular">{formatMoney(payout.amount, payout.currency)}</Table.Cell>
						<Table.Cell><StatusBadge status={payout.status} /></Table.Cell>
						<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(payout.created_at)}</Table.Cell>
						<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(payout.updated_at)}</Table.Cell>
						<Table.Cell class="text-right">
							<Button variant="ghost" size="icon-sm" onclick={() => openDetail(payout)} aria-label={`Open payout ${payout.id}`}>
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
			<Sheet.Title class="font-display text-lg">Payout detail</Sheet.Title>
			<Sheet.Description>Authoritative status from the primary API.</Sheet.Description>
		</Sheet.Header>
		<div class="flex flex-col gap-4 px-4 pb-6">
			{#if detailError}
				<ErrorAlert error={detailError} title="Could not load payout detail" retry={() => selected && openDetail(selected)} />
			{:else if detailLoading && !selected}
				<Skeleton class="h-40" />
			{:else if selected}
				<div class="flex items-center justify-between gap-2">
					<span class="font-mono text-lg font-bold tabular">{formatMoney(selected.amount, selected.currency)}</span>
					<StatusBadge status={selected.status} />
				</div>
				<dl class="grid grid-cols-[7rem_1fr] gap-x-3 gap-y-2 text-sm">
					<dt class="text-muted-foreground">Payout ID</dt>
					<dd class="flex items-center gap-1 break-all font-mono text-xs">{selected.id}<CopyButton value={selected.id} label="Copy payout ID" /></dd>
					<dt class="text-muted-foreground">Created</dt>
					<dd class="font-mono text-xs">{formatDate(selected.created_at)}</dd>
					<dt class="text-muted-foreground">Updated</dt>
					<dd class="font-mono text-xs">{formatDate(selected.updated_at)}</dd>
				</dl>
				{#if ['REQUESTED', 'PROCESSING'].includes(selected.status)}
					<div class="flex items-center gap-2 rounded border-2 border-border bg-muted p-3 text-sm" aria-live="polite">
						<Spinner class="size-4" />Waiting for provider payout confirmation. Refresh to read the latest status.
					</div>
				{/if}
				<Button variant="outline" class="w-fit border-2 border-border shadow-brutal-sm" onclick={() => selected && openDetail(selected)}>
					<RefreshCwIcon data-icon="inline-start" />Refresh detail
				</Button>
			{/if}
		</div>
	</Sheet.Content>
</Sheet.Root>
