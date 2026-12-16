<script lang="ts">
	import * as AlertDialog from '#lib/components/ui/alert-dialog/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';

	let {
		open = $bindable(false),
		title,
		description,
		confirmLabel = 'Confirm',
		cancelLabel = 'Cancel',
		pending = false,
		onConfirm
	}: {
		open?: boolean;
		title: string;
		description: string;
		confirmLabel?: string;
		cancelLabel?: string;
		pending?: boolean;
		onConfirm: () => void | Promise<void>;
	} = $props();
</script>

<AlertDialog.Root bind:open>
	<AlertDialog.Content class="border-2 border-border shadow-brutal-lg">
		<AlertDialog.Header>
			<AlertDialog.Title class="font-display text-lg">{title}</AlertDialog.Title>
			<AlertDialog.Description>{description}</AlertDialog.Description>
		</AlertDialog.Header>
		<AlertDialog.Footer>
			<AlertDialog.Cancel variant="outline" class="border-2 border-border" disabled={pending}>{cancelLabel}</AlertDialog.Cancel>
			<AlertDialog.Action variant="destructive" class="border-2 border-destructive" disabled={pending} onclick={onConfirm}>
				{#if pending}<Spinner data-icon="inline-start" />{/if}
				{confirmLabel}
			</AlertDialog.Action>
		</AlertDialog.Footer>
	</AlertDialog.Content>
</AlertDialog.Root>
