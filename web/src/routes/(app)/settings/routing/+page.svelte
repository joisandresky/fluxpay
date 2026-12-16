<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Alert from '#lib/components/ui/alert/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Checkbox } from '#lib/components/ui/checkbox/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import RouteIcon from '@lucide/svelte/icons/route';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import SaveIcon from '@lucide/svelte/icons/save';
	import InfoIcon from '@lucide/svelte/icons/info';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import { ApiError } from '#lib/api/errors.js';
	import { apiFetch } from '#lib/api/client.js';
	import { toastError, toastInfo, toastSuccess } from '#lib/feedback.js';
	import type { ApiEnvelope, RoutingView } from '#lib/types.js';

	type DraftRule = { enabled: boolean; priority: string };

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
	const role = $derived(page.data.role);
	let routing = $state<RoutingView | null>(null);
	let draft = $state<Record<string, DraftRule>>({});
	let loading = $state(true);
	let error = $state<unknown>(null);
	let saveError = $state<unknown>(null);
	let saving = $state(false);
	let invalidPriority = $state<string | null>(null);

	function resetDraft(view: RoutingView) {
		draft = Object.fromEntries(
			view.providers.map((provider) => [
				provider.id,
				{ enabled: provider.enabled, priority: String(provider.priority) }
			])
		);
		invalidPriority = null;
	}

	async function load(id: string, signal?: AbortSignal, silent = false) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const response = await apiFetch<ApiEnvelope<RoutingView>>('/routing', { merchantId: id, signal });
			routing = response.data;
			resetDraft(response.data);
			saveError = null;
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'Routing refresh failed');
			else {
				error = err;
				toastError(err, 'Could not load routing');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	function refresh() {
		if (!merchantId) return;
		toastInfo('Refreshing routing');
		void load(merchantId);
	}

	async function saveRouting(event: SubmitEvent) {
		event.preventDefault();
		if (!merchantId || !routing || saving || role !== 'owner') return;
		saveError = null;
		invalidPriority = null;
		const rules = [];
		for (const provider of routing.providers) {
			const rule = draft[provider.id];
			if (!rule) continue;
			const priority = Number(rule.priority);
			if (!Number.isInteger(priority) || priority < 0 || priority > 1_000_000) {
				invalidPriority = `Priority for ${provider.id} must be a whole number between 0 and 1,000,000.`;
				return;
			}
			rules.push({ provider_id: provider.id, enabled: rule.enabled, priority });
		}
		if (!rules.some((rule) => rule.enabled)) {
			saveError = new Error('Enable at least one provider before saving routing.');
			return;
		}
		saving = true;
		try {
			const response = await apiFetch<ApiEnvelope<RoutingView>>('/routing', {
				merchantId,
				method: 'PUT',
				body: { version: routing.version, rules }
			});
			routing = response.data;
			resetDraft(response.data);
			toastSuccess('Routing updated', `Configuration version ${response.data.version}`);
		} catch (err) {
			saveError = err;
			if (err instanceof ApiError && err.code === 'ROUTING_VERSION_CONFLICT') {
				toastError(err, 'Routing changed elsewhere — refresh and try again');
			} else {
				toastError(err, 'Could not save routing');
			}
		} finally {
			saving = false;
		}
	}

	$effect(() => {
		const id = merchantId;
		if (!browser || !id) return;
		const controller = new AbortController();
		void load(id, controller.signal);
		return () => controller.abort();
	});
</script>

<PageHeader title="Routing" description="Choose which configured providers are eligible for new payment attempts and in what order.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={refresh} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
	{/snippet}
</PageHeader>

{#if role !== 'owner'}
	<Alert.Root>
		<InfoIcon />
		<Alert.Title>Viewer access is read-only</Alert.Title>
		<Alert.Description>
			You can inspect effective provider priorities and capabilities. Only merchant owners can update routing rules.
		</Alert.Description>
	</Alert.Root>
{/if}

{#if error}
	<ErrorAlert {error} title="Could not load routing" retry={refresh} />
{/if}

{#if saveError}
	<ErrorAlert error={saveError} title="Could not save routing" />
{/if}

<Panel
	title="Configured providers"
	description="Lowest priority number wins; ties break deterministically by provider ID. Server origins and tokens are never exposed."
>
	{#if loading}
		<div class="flex flex-col gap-2">
			{#each [1, 2, 3] as row (row)}<Skeleton class="h-12" />{/each}
		</div>
	{:else if routing}
		<div class="mb-3 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
			<Badge variant="outline" class="border-border bg-card font-mono">version {routing.version}</Badge>
			<Badge variant="secondary" class="border border-border">
				{routing.source === 'merchant' ? 'Merchant rules' : 'Environment defaults'}
			</Badge>
			<span class="font-mono">{routing.selection}</span>
		</div>
		{#if routing.providers.length === 0}
			<Empty.Root>
				<Empty.Header>
					<Empty.Media variant="icon"><RouteIcon /></Empty.Media>
					<Empty.Title>No providers configured</Empty.Title>
					<Empty.Description>Set PSP_ROUTING_JSON on the API and worker processes to enable provider routing.</Empty.Description>
				</Empty.Header>
			</Empty.Root>
		{:else if role === 'owner'}
			<form onsubmit={saveRouting} class="flex flex-col gap-4" novalidate>
				<Table.Root>
					<Table.Header>
						<Table.Row>
							<Table.Head>Provider</Table.Head>
							<Table.Head>Enabled</Table.Head>
							<Table.Head>Priority</Table.Head>
							<Table.Head>Capabilities</Table.Head>
						</Table.Row>
					</Table.Header>
					<Table.Body>
						{#each routing.providers as provider (provider.id)}
							{@const rule = draft[provider.id]}
							<Table.Row>
								<Table.Cell>
									<div class="font-mono text-xs font-semibold">{provider.id}</div>
									{#if rule?.enabled !== provider.enabled || Number(rule?.priority) !== provider.priority}
										<span class="text-[0.65rem] text-muted-foreground">unsaved</span>
									{:else if provider.overridden}
										<span class="text-[0.65rem] text-muted-foreground">merchant override</span>
									{/if}
								</Table.Cell>
								<Table.Cell>
									{#if rule}
										<Field.Field orientation="horizontal">
											<Checkbox
												id={`routing-enabled-${provider.id}`}
												checked={rule.enabled}
												onCheckedChange={(checked) => (draft = { ...draft, [provider.id]: { ...rule, enabled: Boolean(checked) } })}
											/>
											<Field.FieldLabel for={`routing-enabled-${provider.id}`} class="text-xs">
												{rule.enabled ? 'Enabled' : 'Disabled'}
											</Field.FieldLabel>
										</Field.Field>
									{/if}
								</Table.Cell>
								<Table.Cell>
									{#if rule}
										<Field.Field class="max-w-[9rem]">
											<Field.FieldLabel for={`routing-priority-${provider.id}`} class="sr-only">Priority for {provider.id}</Field.FieldLabel>
											<Input
												id={`routing-priority-${provider.id}`}
												type="number"
												min="0"
												max="1000000"
												step="1"
												value={rule.priority}
												oninput={(event) => (draft = { ...draft, [provider.id]: { ...rule, priority: (event.currentTarget as HTMLInputElement).value } })}
												aria-invalid={invalidPriority ? 'true' : undefined}
											/>
										</Field.Field>
									{/if}
								</Table.Cell>
								<Table.Cell>
									<div class="flex flex-wrap gap-1">
										{#each provider.capabilities as capability (`${capability.method}-${capability.capture_mode}`)}
											<Badge variant="secondary" class="border border-border font-mono text-[0.65rem]">
												{capability.method} · {capability.capture_mode}
											</Badge>
										{/each}
									</div>
								</Table.Cell>
							</Table.Row>
						{/each}
					</Table.Body>
				</Table.Root>
				{#if invalidPriority}
					<div class="text-sm font-medium text-destructive" role="alert">{invalidPriority}</div>
				{/if}
				<div class="flex flex-wrap items-center gap-2">
					<Button type="submit" disabled={saving} class="nb-press border-2 border-border shadow-brutal-sm">
						{#if saving}<Spinner data-icon="inline-start" />Saving…{:else}<SaveIcon data-icon="inline-start" />{/if}
						Save routing
					</Button>
					<span class="text-xs text-muted-foreground">
						Saving creates a new merchant routing version and records an audit event. In-flight provider operations keep their recorded route.
					</span>
				</div>
			</form>
		{:else}
			<Table.Root>
				<Table.Header>
					<Table.Row>
						<Table.Head>Provider</Table.Head>
						<Table.Head>Enabled</Table.Head>
						<Table.Head class="text-right">Priority</Table.Head>
						<Table.Head>Capabilities</Table.Head>
					</Table.Row>
				</Table.Header>
				<Table.Body>
					{#each routing.providers as provider (provider.id)}
						<Table.Row>
							<Table.Cell class="font-mono text-xs font-semibold">{provider.id}</Table.Cell>
							<Table.Cell>
								{#if provider.enabled}
									<Badge variant="outline" class="border-border bg-card">Enabled</Badge>
								{:else}
									<Badge variant="secondary" class="border border-border">Disabled</Badge>
								{/if}
							</Table.Cell>
							<Table.Cell class="text-right font-mono text-xs tabular">{provider.priority}</Table.Cell>
							<Table.Cell>
								<div class="flex flex-wrap gap-1">
									{#each provider.capabilities as capability (`${capability.method}-${capability.capture_mode}`)}
										<Badge variant="secondary" class="border border-border font-mono text-[0.65rem]">
											{capability.method} · {capability.capture_mode}
										</Badge>
									{/each}
								</div>
							</Table.Cell>
						</Table.Row>
					{/each}
				</Table.Body>
			</Table.Root>
		{/if}
	{:else}
		<p class="text-sm text-muted-foreground">No routing data available.</p>
	{/if}
</Panel>
