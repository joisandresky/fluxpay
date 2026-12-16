<script lang="ts">
	import CheckIcon from '@lucide/svelte/icons/check';
	import CopyIcon from '@lucide/svelte/icons/copy';
	import { Button } from '#lib/components/ui/button/index.js';
	import { copyWithToast } from '#lib/feedback.js';

	let {
		value,
		label = 'Copy',
		variant = 'ghost',
		size = 'icon-sm',
		showLabel = false,
		class: className = ''
	}: {
		value: string;
		label?: string;
		variant?: 'default' | 'outline' | 'secondary' | 'ghost' | 'destructive' | 'link';
		size?: 'default' | 'sm' | 'xs' | 'icon' | 'icon-sm' | 'icon-xs';
		showLabel?: boolean;
		class?: string;
	} = $props();

	let copied = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;

	async function handleCopy() {
		await copyWithToast(value, label);
		copied = true;
		if (timer) clearTimeout(timer);
		timer = setTimeout(() => (copied = false), 1400);
	}
</script>

<Button
	{variant}
	{size}
	class={className}
	aria-label={showLabel ? undefined : label}
	title={label}
	onclick={handleCopy}
>
	{#if copied}
		<CheckIcon data-icon={showLabel ? 'inline-start' : undefined} />
	{:else}
		<CopyIcon data-icon={showLabel ? 'inline-start' : undefined} />
	{/if}
	{#if showLabel}{copied ? 'Copied' : label}{/if}
</Button>
