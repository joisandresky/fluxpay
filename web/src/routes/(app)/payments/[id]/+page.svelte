<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Card from '#lib/components/ui/card/index.js';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Textarea } from '#lib/components/ui/textarea/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import ArrowLeftIcon from '@lucide/svelte/icons/arrow-left';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import CheckCircle2Icon from '@lucide/svelte/icons/check-circle-2';
	import CircleDotIcon from '@lucide/svelte/icons/circle-dot';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import StatusBadge from '#lib/components/shared/StatusBadge.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import CopyButton from '#lib/components/shared/CopyButton.svelte';
	import ConfirmDialog from '#lib/components/shared/ConfirmDialog.svelte';
	import { ApiError } from '#lib/api/errors.js';
	import { apiFetch } from '#lib/api/client.js';
	import { toastError, toastInfo, toastPending, toastSuccess } from '#lib/feedback.js';
	import { formatDate, formatMoney, idempotencyKey } from '#lib/format.js';
	import type { ApiEnvelope, PaymentDetail, Refund } from '#lib/types.js';

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
	const role = $derived(page.data.role);
	const paymentId = $derived(page.params.id ?? '');
	let detail = $state<PaymentDetail | null>(null);
	let loading = $state(true);
	let error = $state<unknown>(null);
	let refreshing = $state(false);
	let pollErrorShown = false;
	let timer: ReturnType<typeof setInterval> | undefined;

	const shouldPoll = $derived(
		detail !== null &&
			(['REQUIRES_PAYMENT', 'PROCESSING', 'AUTHORIZED'].includes(detail.status) ||
				detail.refund_totals.reserved > 0 ||
				detail.settlement_summary?.settlement_state === 'SETTLEMENT_REQUESTED')
	);

	async function load(id: string, payment: string, silent = false, signal?: AbortSignal) {
		if (!silent) {
			loading = true;
			error = null;
		} else {
			refreshing = true;
		}
		try {
			const response = await apiFetch<ApiEnvelope<PaymentDetail>>(`/payments/${encodeURIComponent(payment)}`, {
				merchantId: id,
				signal
			});
			detail = response.data;
			pollErrorShown = false;
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) {
				if (!pollErrorShown) {
					pollErrorShown = true;
					toastError(err, 'Background status refresh failed');
				}
			} else {
				error = err;
				toastError(err, 'Could not load payment');
			}
		} finally {
			if (!signal?.aborted) {
				loading = false;
				refreshing = false;
			}
		}
	}

	function refresh() {
		if (!merchantId || !paymentId) return;
		toastInfo('Refreshing payment');
		void load(merchantId, paymentId, true);
	}

	$effect(() => {
		const id = merchantId;
		const payment = paymentId;
		if (!browser || !id || !payment) return;
		const controller = new AbortController();
		void load(id, payment, false, controller.signal);
		return () => controller.abort();
	});

	$effect(() => {
		const id = merchantId;
		const payment = paymentId;
		const polling = shouldPoll;
		if (!browser || !id || !payment || !polling) {
			if (timer) {
				clearInterval(timer);
				timer = undefined;
			}
			return;
		}
		timer = setInterval(() => {
			if (document.visibilityState === 'visible') void load(id, payment, true);
		}, 3000);
		return () => {
			if (timer) {
				clearInterval(timer);
				timer = undefined;
			}
		};
	});

	const timeline = $derived.by(() => {
		if (!detail) return [];
		const items: { label: string; timestamp: string | null; tone: 'success' | 'pending' | 'danger' | 'neutral'; detail?: string }[] = [
			{ label: 'Payment created', timestamp: detail.created_at, tone: 'neutral' }
		];
		for (const attempt of detail.attempts) {
			const tone = attempt.status === 'CAPTURED' || attempt.status === 'AUTHORIZED' ? 'success' : attempt.status === 'DECLINED' || attempt.status === 'VOIDED' ? 'danger' : 'pending';
			items.push({
				label: `Attempt ${attempt.status}`,
				timestamp: attempt.updated_at,
				tone,
				detail: `Attempt ${attempt.id}`
			});
		}
		if (detail.refund_totals.reserved > 0 || detail.refund_totals.succeeded > 0 || detail.refund_totals.failed > 0) {
			items.push({
				label: 'Refund activity',
				timestamp: null,
				tone: detail.refund_totals.reserved > 0 ? 'pending' : 'neutral',
				detail: `Reserved ${formatMoney(detail.refund_totals.reserved)} · Succeeded ${formatMoney(detail.refund_totals.succeeded)} · Failed ${formatMoney(detail.refund_totals.failed)}`
			});
		}
		if (detail.settlement_summary) {
			items.push({
				label: `Settlement ${detail.settlement_summary.settlement_state}`,
				timestamp: null,
				tone: detail.settlement_summary.settlement_state === 'SETTLED' ? 'success' : 'pending',
				detail: `Gross ${formatMoney(detail.settlement_summary.gross_amount)} · Refunded before settlement ${formatMoney(detail.settlement_summary.refunded_before_settlement)} · Net ${formatMoney(detail.settlement_summary.net_amount)}`
			});
		}
		return items;
	});

	let refundAmount = $state('');
	let refundReason = $state('');
	let refundAmountError = $state<string | null>(null);
	let refundReasonError = $state<string | null>(null);
	let refundFormError = $state<unknown>(null);
	let refundSubmitting = $state(false);
	let refundAttemptKey: string | null = null;
	let refundAttemptPayload: string | null = null;

	async function submitRefund(event: SubmitEvent) {
		event.preventDefault();
		if (!merchantId || !detail || refundSubmitting) return;
		refundAmountError = null;
		refundReasonError = null;
		refundFormError = null;
		const parsed = Number(refundAmount);
		if (!Number.isInteger(parsed) || parsed < 1) {
			refundAmountError = 'Enter a positive whole-rupiah amount.';
			return;
		}
		if (parsed > detail.refundable_amount) {
			refundAmountError = `Amount exceeds refundable balance (${formatMoney(detail.refundable_amount)}).`;
			return;
		}
		const reason = refundReason.trim();
		if (reason.length > 255) {
			refundReasonError = 'Reason must be 255 characters or fewer.';
			return;
		}
		const payload = { amount: parsed, ...(reason ? { reason } : {}) };
		const payloadKey = JSON.stringify(payload);
		if (payloadKey !== refundAttemptPayload || !refundAttemptKey) {
			refundAttemptPayload = payloadKey;
			refundAttemptKey = idempotencyKey('refund');
		}
		refundSubmitting = true;
		try {
			const response = await apiFetch<ApiEnvelope<Refund>>(`/payments/${encodeURIComponent(detail.id)}/refunds`, {
				merchantId,
				method: 'POST',
				idempotencyKey: refundAttemptKey,
				body: payload
			});
			toastPending('Refund requested', `${formatMoney(response.data.amount)} is reserved and will update after provider confirmation.`);
			refundAmount = '';
			refundReason = '';
			refundAttemptKey = null;
			refundAttemptPayload = null;
			await load(merchantId, detail.id, true);
		} catch (err) {
			const apiError = err instanceof ApiError ? err : null;
			if (apiError?.code === 'REFUND_EXCEEDS_CAPTURE') {
				refundAmountError = 'Amount exceeds the remaining captured amount.';
			} else if (apiError?.code === 'INSUFFICIENT_BALANCE') {
				refundFormError = err;
			} else {
				refundFormError = err;
				toastError(err, 'Could not request refund');
			}
		} finally {
			refundSubmitting = false;
		}
	}

	let captureOpen = $state(false);
	let cancelOpen = $state(false);
	let actionPending = $state(false);
	let actionError = $state<unknown>(null);

	async function runPaymentAction(action: 'capture' | 'cancel') {
		if (!merchantId || !detail || actionPending) return;
		actionError = null;
		actionPending = true;
		try {
			const response = await apiFetch<ApiEnvelope<{ payment_id: string; status: string; operation_id: string | null }>>(
				`/payments/${encodeURIComponent(detail.id)}/${action}`,
				{ merchantId, method: 'POST' }
			);
			const result = response.data;
			if (action === 'capture') {
				toastPending('Capture requested', 'Waiting for provider confirmation. This page will poll the authoritative status.');
			} else if (result.operation_id) {
				toastPending('Cancellation requested', 'Waiting for provider void confirmation.');
			} else {
				toastSuccess('Payment canceled', 'This unpaid intent cannot accept new attempts.');
			}
			captureOpen = false;
			cancelOpen = false;
			await load(merchantId, detail.id, true);
		} catch (err) {
			actionError = err;
			toastError(err, action === 'capture' ? 'Could not capture payment' : 'Could not cancel payment');
			captureOpen = false;
			cancelOpen = false;
		} finally {
			actionPending = false;
		}
	}
</script>

<div class="flex flex-wrap items-center justify-between gap-2">
	<Button variant="ghost" size="sm" href="/payments" class="border-2 border-border bg-card shadow-brutal-sm">
		<ArrowLeftIcon data-icon="inline-start" />Payments
	</Button>
	<Button variant="outline" size="sm" onclick={refresh} disabled={loading || refreshing} class="border-2 border-border shadow-brutal-sm">
		{#if refreshing}<Spinner data-icon="inline-start" />{:else}<RefreshCwIcon data-icon="inline-start" />{/if}
		Refresh
	</Button>
</div>

{#if loading && !detail}
	<div class="flex flex-col gap-4">
		<Skeleton class="h-24 rounded-lg border-2 border-border" />
		<Skeleton class="h-48 rounded-lg border-2 border-border" />
	</div>
{:else if error}
	<ErrorAlert {error} title="Could not load payment" retry={() => merchantId && load(merchantId, paymentId)} />
{:else if detail}
	<PageHeader title={detail.order_ref} description={`Payment intent ${detail.id}`}>
		{#snippet actions()}
			{#if detail}<StatusBadge status={detail.status} class="h-6 px-3 text-sm" />{/if}
			{#if shouldPoll}
				<Badge variant="outline" class="gap-1.5 border-border bg-card" aria-live="polite">
					<Spinner class="size-3" aria-label="Live polling" />Live status
				</Badge>
			{/if}
		{/snippet}
	</PageHeader>

	{#if role === 'owner' && ['REQUIRES_PAYMENT', 'AUTHORIZED'].includes(detail.status)}
		<Panel
			title="Payment actions"
			description={detail.status === 'AUTHORIZED'
				? 'Capture the full authorized amount or cancel/void the authorization. Provider actions are queued and confirmed asynchronously.'
				: 'Cancel this unpaid intent. No new checkout attempt can start after cancellation.'}
		>
			{#if actionError}<ErrorAlert error={actionError} title="Could not update payment" class="mb-3" />{/if}
			<div class="flex flex-wrap gap-2">
				{#if detail.status === 'AUTHORIZED'}
					<Button class="nb-press border-2 border-border shadow-brutal-sm" onclick={() => (captureOpen = true)}>
						Capture authorization
					</Button>
					<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={() => (cancelOpen = true)}>
						Cancel authorization
					</Button>
				{:else}
					<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={() => (cancelOpen = true)}>
						Cancel payment
					</Button>
				{/if}
			</div>
		</Panel>
	{/if}

	<div class="grid gap-4 md:grid-cols-3">
		<Card.Root class="nb-card md:col-span-2">
			<Card.Header>
				<Card.Description class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Amount</Card.Description>
				<Card.Title class="font-mono text-3xl font-bold tabular">{formatMoney(detail.amount, detail.currency)}</Card.Title>
			</Card.Header>
			<Card.Content class="flex flex-col gap-3">
				<div class="grid gap-3 sm:grid-cols-2">
					<div>
						<div class="text-xs text-muted-foreground">Order reference</div>
						<div class="font-medium">{detail.order_ref}</div>
					</div>
					<div>
						<div class="text-xs text-muted-foreground">Payment ID</div>
						<div class="flex items-center gap-1 font-mono text-xs">
							<span class="break-all">{detail.id}</span>
							<CopyButton value={detail.id} label="Copy payment ID" />
						</div>
					</div>
					<div>
						<div class="text-xs text-muted-foreground">Capture mode</div>
						<div class="font-medium">{detail.capture_mode}</div>
					</div>
					<div>
						<div class="text-xs text-muted-foreground">Version</div>
						<div class="font-mono text-sm">{detail.version}</div>
					</div>
					<div>
						<div class="text-xs text-muted-foreground">Created</div>
						<div class="font-mono text-xs">{formatDate(detail.created_at)}</div>
					</div>
					<div>
						<div class="text-xs text-muted-foreground">Expires</div>
						<div class="font-mono text-xs">{formatDate(detail.expires_at)}</div>
					</div>
				</div>
				{#if detail.description}
					<div class="rounded border-2 border-border bg-muted p-3 text-sm">
						<span class="text-xs text-muted-foreground">Description: </span>{detail.description}
					</div>
				{/if}
			</Card.Content>
		</Card.Root>

		<Card.Root class="nb-card">
			<Card.Header>
				<Card.Title class="font-display text-base">Refund & settlement summary</Card.Title>
				<Card.Description>Derived from the payment detail API.</Card.Description>
			</Card.Header>
			<Card.Content class="flex flex-col gap-3 text-sm">
				<div class="grid grid-cols-2 gap-2">
					<div class="rounded border-2 border-border bg-muted p-2">
						<div class="text-xs text-muted-foreground">Refundable now</div>
						<div class="font-mono font-bold tabular">{formatMoney(detail.refundable_amount)}</div>
					</div>
					<div class="rounded border-2 border-border bg-muted p-2">
						<div class="text-xs text-muted-foreground">Reserved</div>
						<div class="font-mono font-bold tabular">{formatMoney(detail.refund_totals.reserved)}</div>
					</div>
					<div class="rounded border-2 border-border bg-muted p-2">
						<div class="text-xs text-muted-foreground">Refunded</div>
						<div class="font-mono font-bold tabular">{formatMoney(detail.refund_totals.succeeded)}</div>
					</div>
					<div class="rounded border-2 border-border bg-muted p-2">
						<div class="text-xs text-muted-foreground">Failed</div>
						<div class="font-mono font-bold tabular">{formatMoney(detail.refund_totals.failed)}</div>
					</div>
				</div>
				{#if detail.settlement_summary}
					<div class="rounded border-2 border-border bg-card p-3">
						<div class="mb-2 flex items-center justify-between gap-2">
							<span class="font-semibold">Settlement</span>
							<StatusBadge status={detail.settlement_summary.settlement_state} />
						</div>
						<div class="grid grid-cols-2 gap-1 font-mono text-xs">
							<span class="text-muted-foreground">Gross</span><span class="text-right">{formatMoney(detail.settlement_summary.gross_amount)}</span>
							<span class="text-muted-foreground">Refunded before settlement</span><span class="text-right">{formatMoney(detail.settlement_summary.refunded_before_settlement)}</span>
							<span class="text-muted-foreground">Settled</span><span class="text-right">{formatMoney(detail.settlement_summary.settled_amount)}</span>
							<span class="text-muted-foreground">Fee</span><span class="text-right">{formatMoney(detail.settlement_summary.fee_amount)}</span>
							<span class="text-muted-foreground">Net</span><span class="text-right">{formatMoney(detail.settlement_summary.net_amount)}</span>
						</div>
					</div>
				{:else}
					<div class="text-xs text-muted-foreground">No capture allocation or settlement summary yet.</div>
				{/if}
			</Card.Content>
		</Card.Root>
	</div>

	<div class="grid gap-4 lg:grid-cols-2">
		<Panel title="Timeline" description="Derived from payment timestamps, attempts, refund totals and settlement summary.">
			{#if timeline.length === 0}
				<Empty.Root><Empty.Header><Empty.Title>No timeline events</Empty.Title></Empty.Header></Empty.Root>
			{:else}
				<ol class="flex flex-col gap-3 border-l-2 border-border pl-4">
					{#each timeline as item, index (index)}
						<li class="relative">
							<span class="absolute -left-[1.42rem] top-1 flex size-4 items-center justify-center rounded-full border-2 border-border bg-card">
								{#if item.tone === 'success'}<CheckCircle2Icon class="size-3" />{:else}<CircleDotIcon class="size-3" />{/if}
							</span>
							<div class="flex flex-wrap items-center justify-between gap-1">
								<span class="text-sm font-semibold">{item.label}</span>
								{#if item.timestamp}<span class="font-mono text-[0.7rem] text-muted-foreground">{formatDate(item.timestamp)}</span>{/if}
							</div>
							{#if item.detail}<div class="font-mono text-xs text-muted-foreground">{item.detail}</div>{/if}
						</li>
					{/each}
				</ol>
			{/if}
		</Panel>

		<Panel title="Attempts" description="Provider attempts recorded for this payment intent.">
			{#if detail.attempts.length === 0}
				<Empty.Root>
					<Empty.Header>
						<Empty.Title>No attempts yet</Empty.Title>
						<Empty.Description>Open the checkout link and confirm a payment method to start an attempt.</Empty.Description>
					</Empty.Header>
				</Empty.Root>
			{:else}
				<Table.Root>
					<Table.Header>
						<Table.Row>
							<Table.Head>Attempt ID</Table.Head>
							<Table.Head>Status</Table.Head>
							<Table.Head>Created</Table.Head>
							<Table.Head>Updated</Table.Head>
						</Table.Row>
					</Table.Header>
					<Table.Body>
						{#each detail.attempts as attempt (attempt.id)}
							<Table.Row>
								<Table.Cell class="font-mono text-xs">{attempt.id}</Table.Cell>
								<Table.Cell><StatusBadge status={attempt.status} /></Table.Cell>
								<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(attempt.created_at)}</Table.Cell>
								<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(attempt.updated_at)}</Table.Cell>
							</Table.Row>
						{/each}
					</Table.Body>
				</Table.Root>
			{/if}
		</Panel>
	</div>

	<Panel
		title="Request refund"
		description={detail.status === 'SUCCEEDED'
			? `Refundable now: ${formatMoney(detail.refundable_amount, detail.currency)}`
			: 'Refunds become available after a payment is captured.'}
	>
		{#if role !== 'owner'}
			<div class="rounded border-2 border-border bg-muted p-3 text-sm">
				Viewer membership is read-only. Ask a merchant owner to request refunds.
			</div>
		{:else if detail.status !== 'SUCCEEDED'}
			<p class="text-sm text-muted-foreground">This intent is not captured yet. A refund can be requested once a capture is confirmed.</p>
		{:else if detail.refundable_amount <= 0}
			<p class="text-sm text-muted-foreground">No refundable amount is currently available for this payment.</p>
		{:else}
			{#if refundFormError}<ErrorAlert error={refundFormError} title="Could not request refund" class="mb-4" />{/if}
			<form onsubmit={submitRefund} class="flex flex-col gap-4" novalidate>
				<Field.FieldGroup class="grid gap-3 sm:grid-cols-2">
					<Field.Field data-invalid={refundAmountError ? 'true' : undefined}>
						<Field.FieldLabel for="refund-amount">Amount (IDR)</Field.FieldLabel>
						<Input id="refund-amount" type="number" min="1" step="1" max={detail.refundable_amount} bind:value={refundAmount} aria-invalid={refundAmountError ? 'true' : undefined} placeholder="50000" />
						{#if refundAmountError}
							<Field.FieldDescription>{refundAmountError}</Field.FieldDescription>
						{:else}
							<Field.FieldDescription>Whole rupiah, up to {formatMoney(detail.refundable_amount, detail.currency)}.</Field.FieldDescription>
						{/if}
					</Field.Field>
					<Field.Field data-invalid={refundReasonError ? 'true' : undefined}>
						<Field.FieldLabel for="refund-reason">Reason <span class="text-muted-foreground">(optional)</span></Field.FieldLabel>
						<Textarea id="refund-reason" bind:value={refundReason} aria-invalid={refundReasonError ? 'true' : undefined} placeholder="requested_by_customer" rows={1} />
						{#if refundReasonError}<Field.FieldDescription>{refundReasonError}</Field.FieldDescription>{/if}
					</Field.Field>
				</Field.FieldGroup>
				<div class="flex flex-wrap items-center gap-2">
					<Button type="submit" disabled={refundSubmitting} class="nb-press border-2 border-border shadow-brutal-sm">
						{#if refundSubmitting}<Spinner data-icon="inline-start" />Requesting…{:else}Request refund{/if}
					</Button>
					<span class="text-xs text-muted-foreground">Accepted requests return 202 and stay pending until the provider outcome is confirmed.</span>
				</div>
			</form>
		{/if}
	</Panel>
{/if}

<ConfirmDialog
	bind:open={captureOpen}
	title="Capture full authorization?"
	description={`This queues a full capture of ${detail ? formatMoney(detail.amount, detail.currency) : 'the authorized amount'}. The payment remains pending until provider confirmation; the response is not success.`}
	confirmLabel="Capture payment"
	cancelLabel="Keep authorized"
	pending={actionPending}
	onConfirm={() => runPaymentAction('capture')}
/>

<ConfirmDialog
	bind:open={cancelOpen}
	title={detail?.status === 'AUTHORIZED' ? 'Cancel and void authorization?' : 'Cancel this payment?'}
	description={detail?.status === 'AUTHORIZED'
		? 'Cancellation is requested and a provider void is queued. The final status is confirmed asynchronously.'
		: 'Canceling an unpaid intent is immediate and prevents new checkout attempts.'}
	confirmLabel={detail?.status === 'AUTHORIZED' ? 'Cancel authorization' : 'Cancel payment'}
	cancelLabel="Keep payment"
	pending={actionPending}
	onConfirm={() => runPaymentAction('cancel')}
/>
