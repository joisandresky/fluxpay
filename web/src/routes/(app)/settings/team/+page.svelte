<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import * as Alert from '#lib/components/ui/alert/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import UsersIcon from '@lucide/svelte/icons/users';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import UserPlusIcon from '@lucide/svelte/icons/user-plus';
	import InfoIcon from '@lucide/svelte/icons/info';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import ConfirmDialog from '#lib/components/shared/ConfirmDialog.svelte';
	import { ApiError } from '#lib/api/errors.js';
	import { apiFetch } from '#lib/api/client.js';
	import { toastError, toastInfo, toastSuccess } from '#lib/feedback.js';
	import { formatDate } from '#lib/format.js';
	import type { ApiEnvelope, MerchantMember } from '#lib/types.js';

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
	const role = $derived(page.data.role);
	let members = $state<MerchantMember[]>([]);
	let loading = $state(true);
	let error = $state<unknown>(null);
	let email = $state('');
	let emailError = $state<string | null>(null);
	let formError = $state<unknown>(null);
	let adding = $state(false);
	let removeTarget = $state<MerchantMember | null>(null);
	let removeOpen = $state(false);
	let removing = $state(false);

	async function load(id: string, signal?: AbortSignal, silent = false) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const response = await apiFetch<ApiEnvelope<MerchantMember[]>>(`/merchants/${encodeURIComponent(id)}/members`, {
				signal
			});
			members = response.data;
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'Member list refresh failed');
			else {
				error = err;
				toastError(err, 'Could not load members');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	async function addMember(event: SubmitEvent) {
		event.preventDefault();
		if (!merchantId || adding) return;
		emailError = null;
		formError = null;
		const normalized = email.trim().toLowerCase();
		if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(normalized)) {
			emailError = 'Enter a valid email address.';
			return;
		}
		adding = true;
		try {
			await apiFetch(`/merchants/${encodeURIComponent(merchantId)}/members`, {
				method: 'POST',
				body: { email: normalized }
			});
			email = '';
			toastSuccess('Viewer added', `${normalized} can now read merchant data.`);
			await load(merchantId, undefined, true);
		} catch (err) {
			const apiError = err instanceof ApiError ? err : null;
			if (apiError?.code === 'MEMBER_ALREADY_EXISTS') {
				emailError = 'That account is already a member of this merchant.';
			} else if (apiError?.status === 404) {
				emailError = 'No active account exists for that email. Ask them to register first.';
			} else {
				formError = err;
				toastError(err, 'Could not add member');
			}
		} finally {
			adding = false;
		}
	}

	async function confirmRemove() {
		if (!merchantId || !removeTarget || removing) return;
		removing = true;
		try {
			await apiFetch(`/merchants/${encodeURIComponent(merchantId)}/members/${encodeURIComponent(removeTarget.user_id)}`, {
				method: 'DELETE'
			});
			toastSuccess('Viewer removed', `${removeTarget.email} loses access on their next request.`);
			removeOpen = false;
			removeTarget = null;
			await load(merchantId, undefined, true);
		} catch (err) {
			toastError(err, 'Could not remove member');
		} finally {
			removing = false;
		}
	}

	function refresh() {
		if (!merchantId) return;
		toastInfo('Refreshing members');
		void load(merchantId);
	}

	$effect(() => {
		const id = merchantId;
		if (!browser || !id || role !== 'owner') return;
		const controller = new AbortController();
		void load(id, controller.signal);
		return () => controller.abort();
	});

	const ownerCount = $derived(members.filter((member) => member.role === 'owner').length);
</script>

<PageHeader title="Team" description="Merchant memberships. Owners manage the business and keys; viewers have read-only access.">
	{#snippet actions()}
		{#if role === 'owner'}
			<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={refresh} disabled={loading}>
				<RefreshCwIcon data-icon="inline-start" />Refresh
			</Button>
		{/if}
	{/snippet}
</PageHeader>

{#if role !== 'owner'}
	<Alert.Root>
		<InfoIcon />
		<Alert.Title>Owner membership required</Alert.Title>
		<Alert.Description>Only a merchant owner can view and manage team members.</Alert.Description>
	</Alert.Root>
{:else}
	{#if error}
		<ErrorAlert {error} title="Could not load members" retry={refresh} />
	{/if}

	<Panel title="Add viewer" description="The account must already be registered. Viewers are read-only and can be removed at any time.">
		{#if formError}<ErrorAlert error={formError} title="Could not add member" class="mb-4" />{/if}
		<form onsubmit={addMember} class="flex flex-col gap-3 sm:flex-row sm:items-end" novalidate>
			<Field.Field class="flex-1" data-invalid={emailError ? 'true' : undefined}>
				<Field.FieldLabel for="member-email">Existing account email</Field.FieldLabel>
				<Input id="member-email" type="email" bind:value={email} aria-invalid={emailError ? 'true' : undefined} placeholder="teammate@example.test" />
				{#if emailError}<Field.FieldDescription>{emailError}</Field.FieldDescription>{/if}
			</Field.Field>
			<Button type="submit" disabled={adding} class="nb-press border-2 border-border shadow-brutal-sm">
				{#if adding}<Spinner data-icon="inline-start" />Adding…{:else}<UserPlusIcon data-icon="inline-start" />Add viewer{/if}
			</Button>
		</form>
	</Panel>

	<Panel title="Members" description={`${members.length} member${members.length === 1 ? '' : 's'} · ${ownerCount} owner${ownerCount === 1 ? '' : 's'}`}>
		{#if loading}
			<div class="flex flex-col gap-2">
				{#each [1, 2, 3] as row (row)}<Skeleton class="h-12" />{/each}
			</div>
		{:else if members.length === 0}
			<Empty.Root>
				<Empty.Header>
					<Empty.Media variant="icon"><UsersIcon /></Empty.Media>
					<Empty.Title>No members found</Empty.Title>
					<Empty.Description>Add a registered account as a viewer to collaborate.</Empty.Description>
				</Empty.Header>
			</Empty.Root>
		{:else}
			<Table.Root>
				<Table.Header>
					<Table.Row>
						<Table.Head>Email</Table.Head>
						<Table.Head>User ID</Table.Head>
						<Table.Head>Role</Table.Head>
						<Table.Head class="text-right">Action</Table.Head>
					</Table.Row>
				</Table.Header>
				<Table.Body>
					{#each members as member (member.user_id)}
						<Table.Row>
							<Table.Cell class="font-medium">{member.email}</Table.Cell>
							<Table.Cell class="font-mono text-xs text-muted-foreground">{member.user_id}</Table.Cell>
							<Table.Cell>
								<Badge variant={member.role === 'owner' ? 'default' : 'secondary'} class="border border-border capitalize">{member.role}</Badge>
							</Table.Cell>
							<Table.Cell class="text-right">
								{#if member.role === 'owner'}
									<span class="text-xs text-muted-foreground">Owner protected</span>
								{:else}
									<Button variant="outline" size="sm" class="border-2 border-border" onclick={() => { removeTarget = member; removeOpen = true; }}>Remove</Button>
								{/if}
							</Table.Cell>
						</Table.Row>
					{/each}
				</Table.Body>
			</Table.Root>
		{/if}
	</Panel>
{/if}

<ConfirmDialog
	bind:open={removeOpen}
	title="Remove viewer?"
	description={`${removeTarget?.email ?? 'This viewer'} will lose access to the merchant on their next request. Their account remains active.`}
	confirmLabel="Remove viewer"
	cancelLabel="Keep viewer"
	pending={removing}
	onConfirm={confirmRemove}
/>
