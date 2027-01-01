<script lang="ts">
  import type { ContextUsage, RateLimitWindow } from '$ai-chat/types.ts';
  import { levelColor, usageBars } from './usage-bars';

  type Props = {
    rateLimits: RateLimitWindow[];
    context: ContextUsage | null;
    // Shown as is, for what has no number of its own (the cost of OpenCode)
    text?: string | null;
    now: number;
  };
  let { rateLimits, context, text = null, now }: Props = $props();
  const bars = $derived(usageBars(rateLimits, context, now));
</script>

{#if bars.length > 0 || text}
  <div class="ms-auto flex max-w-full shrink-0 flex-wrap justify-end gap-x-3" data-annotate="usage-bars">
    {#each bars as bar (bar.label)}
      <div
        class="flex items-center gap-1 whitespace-nowrap"
        role="meter"
        aria-label={bar.name}
        aria-valuemin="0"
        aria-valuemax="100"
        aria-valuenow={Math.min(100, Math.round(bar.percent))}
        aria-valuetext={bar.title}
        title={bar.title}
        data-level={bar.level}
      >
        <span>{bar.label}</span>
        <span class="h-2 w-[50px] overflow-hidden rounded-sm bg-[#3d3d3d]">
          <span class="block h-full" style:width="{Math.min(100, Math.max(0, bar.percent))}%" style:background-color={levelColor(bar.level)}></span>
        </span>
        <span class="min-w-[3ch] text-right text-[#ccc]">{Math.round(bar.percent)}%</span>
      </div>
    {/each}
    {#if text}<span>{text}</span>{/if}
  </div>
{/if}
